## ADDED Requirements

### Requirement: Circular tangency on bounded and trimmed faces

For an analytically established circular tangency between a torus and a plane,
a coaxial cylinder or a coaxial torus, the kernel SHALL distinguish the support
circle from the arcs shared by the bounded patches. A Boolean SHALL reject an
exposed zero-thickness web over a shared interval of retained material,
independently of operand order.

#### Scenario: Bounded contact

- **WHEN** a plane tangent to a ring is restricted to a region that cuts across the contact circle
- **THEN** the bounded intersection returns only the shared arcs
- **AND** a restriction to one point reports point contact and a restriction clear of the circle reports disjoint patches

#### Scenario: A narrow contact remains beside a cutout

- **WHEN** a ring of major radius 6 mm and tube radius 2 mm touches the underside of a plate with a concentric 11.99 mm square through opening
- **THEN** both operand orders refuse the union because the shared arcs leave a zero-thickness web
- **AND** widening the opening to 12.5 mm yields two disjoint closed shells in either order
- **AND** rotating a narrower contact with an 11.99998 mm opening by 17 degrees preserves zero clearance and the refusal in both operand orders

#### Scenario: A third solid covers the contact

- **WHEN** a third solid contains both tangent solids in a many-body union
- **THEN** the union preserves the enclosing solid and its volume
- **AND** a third solid wholly inside the shaft leaves the exposed pinch subject to refusal
