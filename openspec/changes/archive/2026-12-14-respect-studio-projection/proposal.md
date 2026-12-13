# Match reflection rays to the active camera

Headless capture and the desktop use a finite eye even when drawing parallel rays. The desktop also adjusts this eye for one material. Use the viewer camera for both paths so changing projection affects lighting consistently.

Section views bypassed the surface finish for front-facing fragments. Share the exterior shader with the regular solid view while keeping section cap and interior shading separate.
