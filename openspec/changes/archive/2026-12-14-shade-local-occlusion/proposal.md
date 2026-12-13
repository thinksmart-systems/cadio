# Show local ambient occlusion in shaded views

The contact shadow on the ground does not help distinguish neighbouring faces on a part. Render the single-sample identity pass for its depth when studio shadows are active. Sample that depth on the GPU during presentation and attenuate linear light where opposing screen-space samples indicate a nearby recess. This estimate cannot account for off-screen or hidden geometry.
