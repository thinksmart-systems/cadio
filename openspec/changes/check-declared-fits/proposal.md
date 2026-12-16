# Check the document's declared fits during lint

## Why

After a height change, the contact graph correctly measures a 2 mm air gap but the lint report calls a floating lid clean. An intentional 0.125 mm clearance is reported as an unintended near gap. A distance computation failure can also appear as a contact at the bounding boxes.

## What Changes

Evaluate the recorded fit of each visible placed pair, independently of selection and body order. Use actual separation when an explicit fit needs more than a box bound. Expose unverified contact computations. Keep a draft editable when the fit fails or is unavailable. Fit checks alone do not certify face alignment or STEP delivery.
