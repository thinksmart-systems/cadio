# Keep numerical volume independent of the assembly origin

The vector areas of a closed shell sum to zero. A numerical trim can leave a small residual. Integrating from world zero multiplies that residual by the placement even when the shape does not change.

Evaluate the signed shell contributions together in a frame derived from the solid's own vertices. Retain the analytic path for simple solids. Keep incidence, orientation and units unchanged.
