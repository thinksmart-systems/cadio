// Cadio offline WebGL2 & WASM preview harness (zero external dependencies).
// Works in any WebGL2 browser and exports pure math/validation helpers for Node.js verification.

export const MATERIAL_PALETTE = Object.freeze({
  clay: { color: [0.76, 0.72, 0.67], metal: 0.0, rough: 0.75 },
  aluminum: { color: [0.80, 0.82, 0.85], metal: 0.85, rough: 0.30 },
  slate: { color: [0.36, 0.40, 0.45], metal: 0.10, rough: 0.65 },
  acrylic: { color: [0.78, 0.88, 0.94], metal: 0.0, rough: 0.15 },
  brushed_aluminum: { color: [0.78, 0.81, 0.85], metal: 0.85, rough: 0.32 },
  anodized_black: { color: [0.14, 0.15, 0.17], metal: 0.65, rough: 0.38 },
  anodized_red: { color: [0.74, 0.15, 0.14], metal: 0.65, rough: 0.34 },
  anodized_cobalt: { color: [0.15, 0.35, 0.72], metal: 0.65, rough: 0.34 },
  polished_brass: { color: [0.86, 0.68, 0.30], metal: 0.90, rough: 0.22 },
  copper: { color: [0.82, 0.44, 0.28], metal: 0.90, rough: 0.26 },
  chrome_steel: { color: [0.86, 0.88, 0.91], metal: 0.95, rough: 0.16 },
  cast_iron: { color: [0.27, 0.28, 0.30], metal: 0.55, rough: 0.62 },
  clear_acrylic: { color: [0.84, 0.92, 0.96], metal: 0.0, rough: 0.12 },
  carbon_fiber: { color: [0.16, 0.17, 0.19], metal: 0.25, rough: 0.42 },
  matte_abs: { color: [0.85, 0.84, 0.81], metal: 0.0, rough: 0.72 },
  knurled_steel: { color: [0.54, 0.56, 0.59], metal: 0.80, rough: 0.48 },
  rubber_grip: { color: [0.12, 0.12, 0.13], metal: 0.0, rough: 0.88 },
});

const DEFAULT_MATERIAL = { color: [0.72, 0.75, 0.80], metal: 0.35, rough: 0.45 };

/**
 * Convert a Cadio OccurrencePlacement `{ x, y, z, spin, tilt, roll }` (degrees)
 * into a WebGL column-major 4x4 matrix matching `Ry(roll) * Rx(tilt) * Rz(spin)`
 * followed by translation `(x, y, z)`.
 */
export function placementToMat4(p) {
  const deg = Math.PI / 180;
  const sa = Math.sin((p.spin || 0) * deg);
  const ca = Math.cos((p.spin || 0) * deg);
  const sb = Math.sin((p.tilt || 0) * deg);
  const cb = Math.cos((p.tilt || 0) * deg);
  const sg = Math.sin((p.roll || 0) * deg);
  const cg = Math.cos((p.roll || 0) * deg);

  const r00 = cg * ca + sg * sb * sa;
  const r01 = -cg * sa + sg * sb * ca;
  const r02 = sg * cb;

  const r10 = cb * sa;
  const r11 = cb * ca;
  const r12 = -sb;

  const r20 = -sg * ca + cg * sb * sa;
  const r21 = sg * sa + cg * sb * ca;
  const r22 = cg * cb;

  // Column-major layout for WebGL `uniformMatrix4fv(..., false, m)`.
  return new Float32Array([
    r00, r10, r20, 0,
    r01, r11, r21, 0,
    r02, r12, r22, 0,
    p.x || 0, p.y || 0, p.z || 0, 1,
  ]);
}

export function validatePreviewBundle(bundle) {
  if (!bundle || typeof bundle !== "object") {
    throw new Error("preview bundle must be a JSON object");
  }
  if (!bundle.meshes || typeof bundle.meshes !== "object") {
    throw new Error("preview bundle missing `meshes` map");
  }
  if (!Array.isArray(bundle.instances) || bundle.instances.length === 0) {
    throw new Error("preview bundle missing non-empty `instances` array");
  }
  if (!Array.isArray(bundle.frames) || bundle.frames.length === 0) {
    throw new Error("preview bundle missing non-empty `frames` array");
  }

  let totalMeshTriangles = 0;
  for (const [defId, mesh] of Object.entries(bundle.meshes)) {
    if (!Array.isArray(mesh.positions) || !Array.isArray(mesh.normals)) {
      throw new Error(`mesh '${defId}' missing positions/normals arrays`);
    }
    if (mesh.positions.length === 0 || mesh.positions.length !== mesh.normals.length) {
      throw new Error(`mesh '${defId}' has empty or mismatched positions/normals`);
    }
    if (mesh.positions.length % 9 !== 0) {
      throw new Error(`mesh '${defId}' positions length is not a multiple of 9`);
    }
    for (let i = 0; i < mesh.positions.length; i++) {
      if (!Number.isFinite(mesh.positions[i]) || !Number.isFinite(mesh.normals[i])) {
        throw new Error(`mesh '${defId}' contains non-finite vertex data`);
      }
    }
    totalMeshTriangles += mesh.positions.length / 9;
  }

  let totalPlacedTriangles = 0;
  for (const inst of bundle.instances) {
    const mesh = bundle.meshes[inst.definition];
    if (!mesh) {
      throw new Error(`instance '${inst.id}' references unknown mesh '${inst.definition}'`);
    }
    totalPlacedTriangles += mesh.positions.length / 9;
  }

  for (const frame of bundle.frames) {
    if (!Number.isFinite(frame.value) || !frame.poses || typeof frame.poses !== "object") {
      throw new Error("preview frame missing finite `value` or `poses` map");
    }
    for (const inst of bundle.instances) {
      const pose = frame.poses[inst.id];
      if (!pose || !pose.placement) {
        throw new Error(`frame ${frame.value} missing pose for instance '${inst.id}'`);
      }
      const p = pose.placement;
      for (const field of ["x", "y", "z", "spin", "tilt", "roll"]) {
        if (!Number.isFinite(p[field])) {
          throw new Error(`frame ${frame.value} instance '${inst.id}' has non-finite ${field}`);
        }
      }
    }
  }

  return {
    meshCount: Object.keys(bundle.meshes).length,
    instanceCount: bundle.instances.length,
    frameCount: bundle.frames.length,
    totalMeshTriangles,
    totalPlacedTriangles,
  };
}

export function sampleFrame(bundle, paramValue) {
  if (typeof globalThis !== "undefined" && globalThis.cadioWasm && typeof globalThis.cadioWasm.solveFrame === "function") {
    return globalThis.cadioWasm.solveFrame(paramValue);
  }
  const frames = bundle.frames;
  if (!frames || frames.length === 0) {
    return null;
  }
  let best = frames[0];
  let bestDist = Math.abs(frames[0].value - paramValue);
  for (let i = 1; i < frames.length; i++) {
    const dist = Math.abs(frames[i].value - paramValue);
    if (dist < bestDist) {
      bestDist = dist;
      best = frames[i];
    }
  }
  return best;
}

function mat4Perspective(fovRad, aspect, near, far) {
  const f = 1.0 / Math.tan(fovRad * 0.5);
  const nf = 1.0 / (near - far);
  return new Float32Array([
    f / aspect, 0, 0, 0,
    0, f, 0, 0,
    0, 0, (far + near) * nf, -1,
    0, 0, 2 * far * near * nf, 0,
  ]);
}

function mat4LookAt(eye, target, up) {
  let zx = eye[0] - target[0], zy = eye[1] - target[1], zz = eye[2] - target[2];
  let zl = Math.hypot(zx, zy, zz) || 1;
  zx /= zl; zy /= zl; zz /= zl;

  let xx = up[1] * zz - up[2] * zy;
  let xy = up[2] * zx - up[0] * zz;
  let xz = up[0] * zy - up[1] * zx;
  let xl = Math.hypot(xx, xy, xz) || 1;
  xx /= xl; xy /= xl; xz /= xl;

  const yx = zy * xz - zz * xy;
  const yy = zz * xx - zx * xz;
  const yz = zx * xy - zy * xx;

  return new Float32Array([
    xx, yx, zx, 0,
    xy, yy, zy, 0,
    xz, yz, zz, 0,
    -(xx * eye[0] + xy * eye[1] + xz * eye[2]),
    -(yx * eye[0] + yy * eye[1] + yz * eye[2]),
    -(zx * eye[0] + zy * eye[1] + zz * eye[2]),
    1,
  ]);
}

function mat4Mul(a, b) {
  const out = new Float32Array(16);
  for (let col = 0; col < 4; col++) {
    const b0 = b[col * 4], b1 = b[col * 4 + 1], b2 = b[col * 4 + 2], b3 = b[col * 4 + 3];
    out[col * 4]     = a[0] * b0 + a[4] * b1 + a[8]  * b2 + a[12] * b3;
    out[col * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9]  * b2 + a[13] * b3;
    out[col * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
    out[col * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
  }
  return out;
}

const VERT_SRC = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec3 aNormal;
uniform mat4 uViewProj;
uniform mat4 uModel;
out vec3 vNormal;
out vec3 vWorldPos;
void main() {
  vec4 world = uModel * vec4(aPos, 1.0);
  vWorldPos = world.xyz;
  vNormal = normalize(mat3(uModel) * aNormal);
  gl_Position = uViewProj * world;
}`;

const FRAG_SRC = `#version 300 es
precision highp float;
in vec3 vNormal;
in vec3 vWorldPos;
uniform vec3 uColor;
uniform vec3 uEye;
uniform float uMetal;
uniform float uRough;
uniform float uWireframe;
out vec4 outColor;
void main() {
  if (uWireframe > 0.5) {
    outColor = vec4(mix(uColor, vec3(0.95), 0.35), 1.0);
    return;
  }
  vec3 n = normalize(gl_FrontFacing ? vNormal : -vNormal);
  vec3 v = normalize(uEye - vWorldPos);
  vec3 lKey = normalize(vec3(0.55, 0.72, 0.85));
  vec3 lFill = normalize(vec3(-0.70, -0.35, 0.50));
  vec3 lRim = normalize(vec3(0.10, -0.85, -0.45));

  float keyDiff = max(dot(n, lKey), 0.0);
  float fillDiff = max(dot(n, lFill), 0.0) * 0.35;
  float rimDiff = max(dot(n, lRim), 0.0) * 0.25;
  float hemi = 0.22 + 0.16 * (0.5 + 0.5 * n.z);

  vec3 h = normalize(lKey + v);
  float shininess = mix(96.0, 12.0, clamp(uRough, 0.05, 1.0));
  float spec = pow(max(dot(n, h), 0.0), shininess) * mix(0.20, 0.85, uMetal);
  vec3 specTint = mix(vec3(1.0), uColor, uMetal);

  vec3 lit = uColor * (hemi + 0.80 * keyDiff + fillDiff + rimDiff) + specTint * spec;
  lit = pow(clamp(lit, 0.0, 1.0), vec3(1.0 / 2.2));
  outColor = vec4(lit, 1.0);
}`;

function compileShader(gl, type, src) {
  const shader = gl.createShader(type);
  gl.shaderSource(shader, src);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    const info = gl.getShaderInfoLog(shader);
    gl.deleteShader(shader);
    throw new Error(`WebGL shader error: ${info}`);
  }
  return shader;
}

export function mountPreviewViewer(canvas, bundle, onTelemetry) {
  const stats = validatePreviewBundle(bundle);
  const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
  if (!gl) {
    throw new Error("WebGL2 context unavailable in this browser");
  }

  const prog = gl.createProgram();
  gl.attachShader(prog, compileShader(gl, gl.VERTEX_SHADER, VERT_SRC));
  gl.attachShader(prog, compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC));
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    throw new Error(`WebGL link error: ${gl.getProgramInfoLog(prog)}`);
  }

  const locViewProj = gl.getUniformLocation(prog, "uViewProj");
  const locModel = gl.getUniformLocation(prog, "uModel");
  const locColor = gl.getUniformLocation(prog, "uColor");
  const locEye = gl.getUniformLocation(prog, "uEye");
  const locMetal = gl.getUniformLocation(prog, "uMetal");
  const locRough = gl.getUniformLocation(prog, "uRough");
  const locWireframe = gl.getUniformLocation(prog, "uWireframe");

  const gpuMeshes = new Map();
  for (const [defId, mesh] of Object.entries(bundle.meshes)) {
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);

    const posBuf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(mesh.positions), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);

    const normBuf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, normBuf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(mesh.normals), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);

    gpuMeshes.set(defId, { vao, vertexCount: mesh.positions.length / 3 });
  }
  gl.bindVertexArray(null);

  const bounds = bundle.bounds || [[-100, -100, -100], [100, 100, 100]];
  const center = [
    0.5 * (bounds[0][0] + bounds[1][0]),
    0.5 * (bounds[0][1] + bounds[1][1]),
    0.5 * (bounds[0][2] + bounds[1][2]),
  ];
  const diag = Math.hypot(
    bounds[1][0] - bounds[0][0],
    bounds[1][1] - bounds[0][1],
    bounds[1][2] - bounds[0][2],
  ) || 200;

  const camera = {
    yaw: 0.65,
    pitch: 0.42,
    distance: diag * 1.35,
    target: [...center],
  };

  let paramValue = bundle.frames[0].value;
  let wireframe = false;
  let dragging = false;
  let lastX = 0;
  let lastY = 0;

  function resize() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.floor(canvas.clientWidth * dpr));
    const h = Math.max(1, Math.floor(canvas.clientHeight * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    gl.viewport(0, 0, w, h);
  }

  function render() {
    resize();
    gl.enable(gl.DEPTH_TEST);
    gl.clearColor(0.085, 0.095, 0.115, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    const cp = Math.cos(camera.pitch);
    const sp = Math.sin(camera.pitch);
    const eye = [
      camera.target[0] + camera.distance * cp * Math.cos(camera.yaw),
      camera.target[1] + camera.distance * cp * Math.sin(camera.yaw),
      camera.target[2] + camera.distance * sp,
    ];
    const aspect = canvas.width / Math.max(1, canvas.height);
    const proj = mat4Perspective((40 * Math.PI) / 180, aspect, diag * 0.005, diag * 20);
    const view = mat4LookAt(eye, camera.target, [0, 0, 1]);
    const viewProj = mat4Mul(proj, view);

    gl.useProgram(prog);
    gl.uniformMatrix4fv(locViewProj, false, viewProj);
    gl.uniform3fv(locEye, eye);
    gl.uniform1f(locWireframe, wireframe ? 1.0 : 0.0);

    const frame = sampleFrame(bundle, paramValue);
    if (!frame) return;

    for (const inst of bundle.instances) {
      const gpu = gpuMeshes.get(inst.definition);
      const pose = frame.poses[inst.id];
      if (!gpu || !pose) continue;
      const mat = MATERIAL_PALETTE[inst.material] || DEFAULT_MATERIAL;
      const model = pose.matrix ? new Float32Array(pose.matrix) : placementToMat4(pose.placement);
      gl.uniformMatrix4fv(locModel, false, model);
      gl.uniform3fv(locColor, mat.color);
      gl.uniform1f(locMetal, mat.metal);
      gl.uniform1f(locRough, mat.rough);
      gl.bindVertexArray(gpu.vao);
      gl.drawArrays(wireframe ? gl.LINES : gl.TRIANGLES, 0, gpu.vertexCount);
    }
    gl.bindVertexArray(null);

    if (onTelemetry) {
      const p0 = frame.poses["radial5/piston_skirt#1"]?.placement || null;
      onTelemetry({ ...stats, frameValue: frame.value, piston0: p0 });
    }
  }

  canvas.addEventListener("pointerdown", (e) => {
    dragging = true;
    lastX = e.clientX;
    lastY = e.clientY;
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener("pointermove", (e) => {
    if (!dragging) return;
    const dx = e.clientX - lastX;
    const dy = e.clientY - lastY;
    lastX = e.clientX;
    lastY = e.clientY;
    camera.yaw -= dx * 0.008;
    camera.pitch = Math.max(-1.48, Math.min(1.48, camera.pitch + dy * 0.008));
    render();
  });
  canvas.addEventListener("pointerup", () => { dragging = false; });
  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    camera.distance = Math.max(diag * 0.25, Math.min(diag * 6.0, camera.distance * (1 + e.deltaY * 0.0012)));
    render();
  }, { passive: false });

  render();

  return {
    setParam(v) { paramValue = v; render(); },
    setWireframe(enabled) { wireframe = !!enabled; render(); },
    resetView() {
      camera.yaw = 0.65;
      camera.pitch = 0.42;
      camera.distance = diag * 1.35;
      camera.target = [...center];
      render();
    },
    render,
  };
}
