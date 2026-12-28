#!/usr/bin/env node
/**
 * Standalone Rust vs. wasm32-unknown-unknown solver comparison harness (outside Cadio product).
 *
 * Compiles `tools/blend-solver-lab` to both native host binary and `wasm32-unknown-unknown`,
 * then measures:
 * - host-call counts & marshalling overhead (batched vs. per-case),
 * - exact IEEE-754 numerical deviation & SHA-256 replay equality across repeated runs,
 * - denied ambient I/O (zero Wasm imports),
 * - trap isolation, linear memory limit enforcement (--max-memory=4 MiB), and execution timeout.
 *
 * Zero external npm dependencies; runs offline on Node.js >= 20.
 */

import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath } from "node:url";
import { Worker } from "node:worker_threads";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const TARGET_DIR = path.join(
  process.env.TMPDIR || "/tmp",
  "cadio-blend-solver-lab-target",
);
const ITERATIONS = Number(process.env.BLEND_LAB_ITERS || "50");
const MAX_MEMORY_BYTES = 4 * 1024 * 1024; // 4 MiB hard cap

function sha256(buf) {
  return crypto.createHash("sha256").update(buf).digest("hex");
}

function runCmd(cmd, args, opts = {}) {
  return execFileSync(cmd, args, {
    cwd: HERE,
    encoding: "utf8",
    stdio: ["pipe", "pipe", "pipe"],
    ...opts,
  });
}

function buildTargets() {
  fs.mkdirSync(TARGET_DIR, { recursive: true });
  const baseEnv = {
    ...process.env,
    CARGO_TARGET_DIR: TARGET_DIR,
    CARGO_NET_OFFLINE: "true",
  };

  // 1. Native Rust release build
  runCmd("cargo", ["build", "--release", "--offline"], { env: baseEnv });
  const nativeBin = path.join(TARGET_DIR, "release", "blend-solver-lab");

  // 2. wasm32-unknown-unknown release build with zero unsafe exports & 4 MiB linear memory cap
  const wasmEnv = {
    ...baseEnv,
    RUSTFLAGS: `-C link-arg=--export-all -C link-arg=--max-memory=${MAX_MEMORY_BYTES}`,
  };
  runCmd(
    "cargo",
    ["build", "--release", "--offline", "--target", "wasm32-unknown-unknown"],
    { env: wasmEnv },
  );
  const wasmPath = path.join(
    TARGET_DIR,
    "wasm32-unknown-unknown",
    "release",
    "blend-solver-lab.wasm",
  );
  return { nativeBin, wasmPath };
}

function resolveGuestExports(instance) {
  const names = Object.keys(instance.exports);
  const find = (suffix) => {
    const matches = names.filter((n) => n.includes(suffix));
    if (matches.length === 0) {
      throw new Error(`missing wasm export matching ${suffix}`);
    }
    // Prefer exact/shortest matching exported symbol from blend_solver_lab crate.
    matches.sort((a, b) => a.length - b.length);
    return instance.exports[matches[0]];
  };
  return {
    memory: instance.exports.memory,
    prepareInput: find("blend_lab_prepare_input"),
    solveBatch: find("blend_lab_solve_batch"),
    solveSingle: find("blend_lab_solve_single"),
    outputPtr: find("blend_lab_output_ptr"),
    triggerTrap: find("blend_lab_trigger_trap"),
    allocProbe: find("blend_lab_alloc_probe"),
    spinProbe: find("blend_lab_spin_probe"),
  };
}

function wasmSolveBatchOnce(api, inputBytes) {
  const t0 = performance.now();
  const ptr = api.prepareInput(inputBytes.length);
  new Uint8Array(api.memory.buffer, ptr, inputBytes.length).set(inputBytes);
  const t1 = performance.now();
  const outLen = api.solveBatch();
  const t2 = performance.now();
  const outPtr = api.outputPtr();
  const outStr = Buffer.from(
    new Uint8Array(api.memory.buffer, outPtr, outLen),
  ).toString("utf8");
  const t3 = performance.now();
  return {
    outStr,
    hostCalls: 3, // prepareInput + solveBatch + outputPtr
    marshalUs: (t1 - t0 + (t3 - t2)) * 1000,
    solveUs: (t2 - t1) * 1000,
    totalUs: (t3 - t0) * 1000,
  };
}

function wasmSolvePerCaseOnce(api, lineBuffers) {
  let hostCalls = 0;
  let marshalUs = 0;
  let solveUs = 0;
  let out = "";
  const tStart = performance.now();
  for (const buf of lineBuffers) {
    const t0 = performance.now();
    const ptr = api.prepareInput(buf.length);
    new Uint8Array(api.memory.buffer, ptr, buf.length).set(buf);
    const t1 = performance.now();
    const outLen = api.solveSingle();
    const t2 = performance.now();
    const outPtr = api.outputPtr();
    out +=
      Buffer.from(new Uint8Array(api.memory.buffer, outPtr, outLen)).toString(
        "utf8",
      ) + "\n";
    const t3 = performance.now();
    hostCalls += 3;
    marshalUs += (t1 - t0 + (t3 - t2)) * 1000;
    solveUs += (t2 - t1) * 1000;
  }
  return {
    outStr: out,
    hostCalls,
    marshalUs,
    solveUs,
    totalUs: (performance.now() - tStart) * 1000,
  };
}

function maxNumericalDeviation(nativeRows, wasmRows) {
  if (nativeRows.length !== wasmRows.length) {
    return Infinity;
  }
  let maxDev = 0.0;
  const cmp = (a, b) => {
    if (typeof a === "number" && typeof b === "number") {
      maxDev = Math.max(maxDev, Math.abs(a - b));
    } else if (Array.isArray(a) && Array.isArray(b) && a.length === b.length) {
      for (let i = 0; i < a.length; i++) cmp(a[i], b[i]);
    } else if (a && b && typeof a === "object" && typeof b === "object") {
      for (const key of Object.keys(a)) cmp(a[key], b[key]);
    }
  };
  for (let i = 0; i < nativeRows.length; i++) {
    cmp(nativeRows[i], wasmRows[i]);
  }
  return maxDev;
}

async function testExecutionTimeout(wasmPath, deadlineMs) {
  const workerCode = `
    const fs = require("node:fs");
    const { parentPort, workerData } = require("node:worker_threads");
    const mod = new WebAssembly.Module(fs.readFileSync(workerData.wasmPath));
    const inst = new WebAssembly.Instance(mod, {});
    const spinName = Object.keys(inst.exports).find(n => n.includes("blend_lab_spin_probe"));
    parentPort.postMessage("started");
    const res = inst.exports[spinName](0xFFFFFFFF);
    parentPort.postMessage({ done: res });
  `;
  return new Promise((resolve) => {
    const worker = new Worker(workerCode, {
      eval: true,
      workerData: { wasmPath },
    });
    let timer = null;
    let startedAt = null;
    let settled = false;
    const finish = (payload) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      resolve(payload);
    };
    worker.on("message", (msg) => {
      if (msg === "started") {
        startedAt = performance.now();
        timer = setTimeout(async () => {
          const elapsedMs = performance.now() - startedAt;
          await worker.terminate();
          finish({
            timeout_enforced: true,
            deadline_ms: deadlineMs,
            terminated_after_ms: Number(elapsedMs.toFixed(2)),
          });
        }, deadlineMs);
      } else {
        finish({ timeout_enforced: false, unexpected_result: msg });
      }
    });
    worker.on("error", (err) => {
      finish({ timeout_enforced: false, error: String(err) });
    });
  });
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
}

async function main() {
  const rustcVersion = runCmd("rustc", ["--version"]).trim();
  const { nativeBin, wasmPath } = buildTargets();

  const wasmBytes = fs.readFileSync(wasmPath);
  const wasmSha256 = sha256(wasmBytes);
  const nativeSha256 = sha256(fs.readFileSync(nativeBin));
  const sourceSha256 = sha256(fs.readFileSync(path.join(HERE, "src", "lib.rs")));

  // 1. Module import audit (denied ambient I/O)
  const mod = new WebAssembly.Module(wasmBytes);
  const imports = WebAssembly.Module.imports(mod);
  const deniedAmbientIo = imports.length === 0;

  // 2. Native benchmark + wire inputs
  const wireText = runCmd(nativeBin, ["--dump-wire"]);
  const wireLines = wireText
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
  const wireBuf = Buffer.from(wireText, "utf8");
  const wireLineBufs = wireLines.map((l) => Buffer.from(l, "utf8"));

  const nativeBench = JSON.parse(
    runCmd(nativeBin, ["--iters", String(ITERATIONS)]),
  );
  const nativeWireOut1 = runCmd(nativeBin, ["--solve-stdin"], {
    input: wireText,
  });
  const nativeWireOut2 = runCmd(nativeBin, ["--solve-stdin"], {
    input: wireText,
  });
  const nativeWireOut3 = runCmd(nativeBin, ["--solve-stdin"], {
    input: wireText,
  });
  const nativeOutSha = sha256(Buffer.from(nativeWireOut1, "utf8"));
  const nativeReplayIdentical =
    nativeWireOut1 === nativeWireOut2 && nativeWireOut2 === nativeWireOut3;

  // 3. Wasm batched vs per-case execution & timings
  const inst = new WebAssembly.Instance(mod, {});
  const api = resolveGuestExports(inst);

  // Warmup
  wasmSolveBatchOnce(api, wireBuf);
  wasmSolvePerCaseOnce(api, wireLineBufs);

  const batchMarshalSamples = [];
  const batchSolveSamples = [];
  const batchTotalSamples = [];
  let wasmBatchOut = "";
  let batchHostCalls = 0;

  for (let i = 0; i < ITERATIONS; i++) {
    const r = wasmSolveBatchOnce(api, wireBuf);
    wasmBatchOut = r.outStr;
    batchHostCalls = r.hostCalls;
    batchMarshalSamples.push(r.marshalUs);
    batchSolveSamples.push(r.solveUs);
    batchTotalSamples.push(r.totalUs);
  }

  const singleMarshalSamples = [];
  const singleSolveSamples = [];
  const singleTotalSamples = [];
  let wasmPerCaseOut = "";
  let perCaseHostCalls = 0;

  for (let i = 0; i < ITERATIONS; i++) {
    const r = wasmSolvePerCaseOnce(api, wireLineBufs);
    wasmPerCaseOut = r.outStr;
    perCaseHostCalls = r.hostCalls;
    singleMarshalSamples.push(r.marshalUs);
    singleSolveSamples.push(r.solveUs);
    singleTotalSamples.push(r.totalUs);
  }

  const peakMemoryBytes = api.memory.buffer.byteLength;

  // 4. Replay equality across 3 fresh Wasm instances vs Native
  const wasmReplays = [];
  for (let r = 0; r < 3; r++) {
    const fresh = resolveGuestExports(new WebAssembly.Instance(mod, {}));
    wasmReplays.push(wasmSolveBatchOnce(fresh, wireBuf).outStr);
  }
  const wasmReplayIdentical =
    wasmReplays[0] === wasmReplays[1] && wasmReplays[1] === wasmReplays[2];
  const wasmBatchSha = sha256(Buffer.from(wasmBatchOut, "utf8"));
  const wasmPerCaseSha = sha256(Buffer.from(wasmPerCaseOut, "utf8"));

  const nativeRows = nativeWireOut1
    .trim()
    .split("\n")
    .map((l) => JSON.parse(l));
  const wasmRows = wasmBatchOut
    .trim()
    .split("\n")
    .map((l) => JSON.parse(l));
  const maxNumDev = maxNumericalDeviation(nativeRows, wasmRows);
  const ieeeDigestsEqual = nativeRows.every(
    (nr, i) => nr.ieee_bits_sha256 === wasmRows[i].ieee_bits_sha256,
  );

  // 5. Resource limits & isolation probes
  // 5a. Trap isolation
  let trapCaught = false;
  let hostSurvivedAfterTrap = false;
  try {
    const trapApi = resolveGuestExports(new WebAssembly.Instance(mod, {}));
    trapApi.triggerTrap();
  } catch (err) {
    trapCaught = err instanceof WebAssembly.RuntimeError;
    // Fresh instance still solves identically after trap
    const recoveryApi = resolveGuestExports(new WebAssembly.Instance(mod, {}));
    const recovery = wasmSolveBatchOnce(recoveryApi, wireBuf);
    hostSurvivedAfterTrap = sha256(Buffer.from(recovery.outStr, "utf8")) === nativeOutSha;
  }

  // 5b. Memory limit enforcement (4 MiB max linear memory vs 16 MiB alloc probe)
  let oomTrapped = false;
  let oomErrorName = null;
  try {
    const memApi = resolveGuestExports(new WebAssembly.Instance(mod, {}));
    memApi.allocProbe(16 * 1024 * 1024);
  } catch (err) {
    oomTrapped = err instanceof WebAssembly.RuntimeError;
    oomErrorName = err.name;
  }

  // 5c. Execution deadline enforcement via Worker termination
  const timeoutProbe = await testExecutionTimeout(wasmPath, 50);

  const report = {
    experiment: "blend-solver-lab-rust-vs-wasm-v1",
    interface_version: 1,
    host_runtime: {
      platform: `${process.platform}-${process.arch}`,
      node_version: process.version,
      rustc_version: rustcVersion,
      wasm_engine: "v8-webassembly",
    },
    artifacts: {
      source_sha256: sourceSha256,
      native_binary_sha256: nativeSha256,
      wasm_module_sha256: wasmSha256,
      wasm_module_bytes: wasmBytes.length,
    },
    workload: {
      case_count: wireLines.length,
      iterations: ITERATIONS,
      wire_input_bytes: wireBuf.length,
      wire_output_bytes: Buffer.byteLength(wasmBatchOut, "utf8"),
    },
    native_rust: {
      direct_solve_us: nativeBench.direct_solve_us,
      batch_total_us: nativeBench.batch_total_us,
      per_case_total_us: nativeBench.per_case_total_us,
      output_sha256: nativeOutSha,
      replay_3x_identical: nativeReplayIdentical,
      host_validator_all_valid_accepted: nativeBench.all_valid_accepted,
      host_validator_adversarial_rejected: `${nativeBench.adversarial_rejected}/${nativeBench.adversarial_total}`,
    },
    wasm32: {
      batched: {
        host_calls_per_batch: batchHostCalls,
        median_marshal_us: Number(median(batchMarshalSamples).toFixed(3)),
        median_solve_us: Number(median(batchSolveSamples).toFixed(3)),
        median_total_us: Number(median(batchTotalSamples).toFixed(3)),
        output_sha256: wasmBatchSha,
      },
      per_case: {
        host_calls_per_batch: perCaseHostCalls,
        median_marshal_us: Number(median(singleMarshalSamples).toFixed(3)),
        median_solve_us: Number(median(singleSolveSamples).toFixed(3)),
        median_total_us: Number(median(singleTotalSamples).toFixed(3)),
        output_sha256: wasmPerCaseSha,
      },
      peak_linear_memory_bytes: peakMemoryBytes,
      max_linear_memory_cap_bytes: MAX_MEMORY_BYTES,
      replay_3x_identical: wasmReplayIdentical,
    },
    parity: {
      byte_identical_native_vs_wasm_batch: nativeOutSha === wasmBatchSha,
      byte_identical_native_vs_wasm_per_case: nativeOutSha === wasmPerCaseSha,
      ieee_bits_sha256_all_equal: ieeeDigestsEqual,
      max_abs_numerical_deviation_mm: maxNumDev,
      wasm_vs_native_batch_overhead_ratio: Number(
        (median(batchTotalSamples) / Math.max(nativeBench.batch_total_us, 1e-6)).toFixed(3),
      ),
      batch_vs_per_case_host_call_reduction_x: Number(
        (perCaseHostCalls / batchHostCalls).toFixed(2),
      ),
    },
    isolation: {
      wasm_import_count: imports.length,
      denied_ambient_io: deniedAmbientIo,
      trap_caught: trapCaught,
      host_survived_after_trap: hostSurvivedAfterTrap,
      memory_limit_enforced: oomTrapped,
      memory_limit_error: oomErrorName,
      execution_timeout: timeoutProbe,
    },
  };

  console.log(JSON.stringify(report, null, 2));

  // Fail nonzero if any safety, parity, or isolation invariant failed.
  const ok =
    report.parity.byte_identical_native_vs_wasm_batch &&
    report.parity.byte_identical_native_vs_wasm_per_case &&
    report.parity.ieee_bits_sha256_all_equal &&
    report.parity.max_abs_numerical_deviation_mm === 0.0 &&
    report.native_rust.replay_3x_identical &&
    report.wasm32.replay_3x_identical &&
    report.native_rust.host_validator_all_valid_accepted &&
    nativeBench.adversarial_rejected === nativeBench.adversarial_total &&
    report.isolation.denied_ambient_io &&
    report.isolation.trap_caught &&
    report.isolation.host_survived_after_trap &&
    report.isolation.memory_limit_enforced &&
    report.isolation.execution_timeout.timeout_enforced;

  if (!ok) {
    process.exitCode = 1;
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(2);
});
