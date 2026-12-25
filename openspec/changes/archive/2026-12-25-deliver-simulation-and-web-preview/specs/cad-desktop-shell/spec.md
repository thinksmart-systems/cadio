## ADDED Requirements

### Requirement: Driven kinematic joints can be dragged directly in the 3D viewport

The desktop shell SHALL allow users to drag a driven `Revolute` or `Slider` joint handle directly in the 3D viewport. Dragging SHALL project pointer motion onto the joint's active degree of freedom, update the closed-loop mechanism through the zero-rebuild motion fast path without stalling input events, and commit a single undo step on mouse release.

#### Scenario: Dragging a crank revolute handle drives the closed-loop pistons smoothly

- **WHEN** a user grabs the `crank_drive` revolute handle in the 3D viewport and drags across 90 degrees before releasing
- **THEN** the crankshaft, master rod, link rods, and pistons update continuously via `try_set_motion_parameter` and `viewport_event`, and releasing the mouse commits exactly one undo checkpoint
