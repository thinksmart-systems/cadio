## Why

A notch in a bore removes material while preserving its diameter, overall
height and angular bounds. A small notch also fits the task volume tolerance.
An engineer checking a complete cylindrical wall needs the trimmed area.

## What Changes

- Report the area of each connected cylindrical wall through observe.facts.
- Require full wall coverage in benchmark tasks that specify a straight wall
  height. Leave partial fillets and arbitrary surface recognition out of scope.

## Impact

- Affected spec: headless-agent-diagnostics.
- Kernel measures the trimmed faces. The app reports the result and the
  benchmark verifies it alongside independent STEP measurements.
