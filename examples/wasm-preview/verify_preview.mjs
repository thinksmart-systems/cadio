// Offline Node.js verification for the browser/WASM preview harness.
// Usage:
//   node examples/wasm-preview/verify_preview.mjs [path/to/radial5_preview.json]

import assert from "node:assert/strict";
import fs from "node:fs";
import { MATERIAL_PALETTE, placementToMat4, sampleFrame, validatePreviewBundle } from "./preview.js";

function approx(actual, expected, tol = 1e-5, label = "") {
  assert.ok(
    Math.abs(actual - expected) <= tol,
    `${label}: expected ${expected}, got ${actual} (diff ${Math.abs(actual - expected)})`,
  );
}

// 1. Verify placementToMat4 matches Cadio's Ry(roll) * Rx(tilt) * Rz(spin) + translation.
{
  const id = placementToMat4({ x: 10, y: -20, z: 30, spin: 0, tilt: 0, roll: 0 });
  approx(id[0], 1, 1e-6, "id[0]");
  approx(id[5], 1, 1e-6, "id[5]");
  approx(id[10], 1, 1e-6, "id[10]");
  approx(id[12], 10, 1e-6, "tx");
  approx(id[13], -20, 1e-6, "ty");
  approx(id[14], 30, 1e-6, "tz");

  // 90 deg spin about Z maps +X -> +Y, +Y -> -X.
  const rotZ = placementToMat4({ x: 0, y: 0, z: 0, spin: 90, tilt: 0, roll: 0 });
  approx(rotZ[0], 0, 1e-6, "rz col0.x");
  approx(rotZ[1], 1, 1e-6, "rz col0.y");
  approx(rotZ[4], -1, 1e-6, "rz col1.x");
  approx(rotZ[5], 0, 1e-6, "rz col1.y");

  // 90 deg tilt about X maps +Y -> +Z, +Z -> -Y.
  const rotX = placementToMat4({ x: 0, y: 0, z: 0, spin: 0, tilt: 90, roll: 0 });
  approx(rotX[5], 0, 1e-6, "rx col1.y");
  approx(rotX[6], 1, 1e-6, "rx col1.z");
  approx(rotX[9], -1, 1e-6, "rx col2.y");
  approx(rotX[10], 0, 1e-6, "rx col2.z");
}

// 2. Verify all 17 canonical cadio-design Material presets are present.
const canonicalMaterials = [
  "clay", "aluminum", "slate", "acrylic", "brushed_aluminum", "anodized_black",
  "anodized_red", "anodized_cobalt", "polished_brass", "copper", "chrome_steel",
  "cast_iron", "clear_acrylic", "carbon_fiber", "matte_abs", "knurled_steel", "rubber_grip",
];
for (const name of canonicalMaterials) {
  assert.ok(MATERIAL_PALETTE[name], `missing material preset '${name}'`);
}

// 3. Validate a real generated PreviewBundle JSON when provided on argv.
const bundlePath = process.argv[2];
if (bundlePath) {
  const bundle = JSON.parse(fs.readFileSync(bundlePath, "utf8"));
  const stats = validatePreviewBundle(bundle);
  assert.ok(stats.meshCount >= 70, `expected >= 70 meshes, got ${stats.meshCount}`);
  assert.equal(stats.instanceCount, 619, `expected 619 occurrences, got ${stats.instanceCount}`);
  assert.ok(stats.totalPlacedTriangles > 50_000, `expected > 50k triangles, got ${stats.totalPlacedTriangles}`);

  const frame0 = sampleFrame(bundle, 0);
  const p0 = frame0.poses["radial5/piston_skirt#1"].placement;
  approx(p0.x, 0.0, 1e-3, "piston0 x at 0 deg");
  approx(p0.y, 77.0, 1e-3, "piston0 y at 0 deg (TDC)");

  const frame180 = sampleFrame(bundle, 180);
  const p180 = frame180.poses["radial5/piston_skirt#1"].placement;
  approx(p180.x, 0.0, 1e-3, "piston0 x at 180 deg");
  approx(p180.y, 51.0, 1e-3, "piston0 y at 180 deg (BDC)");

  console.log(
    `verify_preview: OK (${stats.meshCount} meshes, ${stats.instanceCount} instances, ${stats.totalPlacedTriangles} triangles, ${stats.frameCount} frames)`,
  );
} else {
  console.log("verify_preview: OK (matrix & material self-tests passed)");
}
