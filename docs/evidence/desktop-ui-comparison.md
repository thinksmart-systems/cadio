# Cadio workbench visual comparison

Compared the GPUI release binary from `6fc459fb5d32d053525dcd7e36b2198fd96b9d54` with the nsh workbench. The removed GPUI shell source is identical at desktop baseline `ec7b1be6acc4ef533c7f7209ff4cf40b7c407e9e`. Both windows opened [Bolted Flange](../../examples/gallery/bolted_flange.cadio) at 1440 × 900 on the same isolated X11 display with the same isometric view and fitted model. The comparison uses the composed desktop windows.

[Dark theme](native-desktop/workbench/dark-model-comparison.png) · [Selected feature and dimension handles](native-desktop/workbench/dark-selected-comparison.png) · [Light theme](native-desktop/workbench/light-model-comparison.png) · [Measured coordinates](native-desktop/workbench/workbench-coordinates.json)

| Workbench anchor | GPUI bounds | nsh bounds |
| --- | --- | --- |
| Open | 113, 4, 24, 24 | 113, 4, 24, 24 |
| Active document tab | 288, 5, 83, 22 | 288, 5, 83, 22 |
| Command search | 1252, 4, 180, 24 | 1252, 4, 180, 24 |
| Create ribbon group | 79, 63, 375, 62 | 79, 63, 375, 62 |
| Browser | 0, 136, 208, 698 | 0, 136, 208, 698 |
| 3D viewport | 213, 136, 978, 698 | 213, 136, 978, 698 |
| Orientation cube | 1091, 142, 88, 106 | 1091, 142, 88, 106 |
| Navigation strip | 589, 798, 226, 30 | 589, 798, 226, 30 |
| Inspector | 1196, 136, 244, 698 | 1196, 136, 244, 698 |
| History strip | 0, 834, 1440, 38 | 0, 834, 1440, 38 |
| Status revision | 127, 877, 18, 18 | 127, 878, 18, 18 |
| Status undo | 272, 877, 31, 18 | 273, 878, 31, 18 |
| Status selection filter | 316, 877, 185, 18 | 317, 878, 186, 18 |

Bounds are reported as window-relative x, y, width and height in logical pixels at 1×. Of the 29 measured handles, 20 matched exactly and 28 matched within one logical pixel on each coordinate. The GPUI feature-row handle includes the trailing 20-pixel visibility control. The nsh row measures the selection target and publishes the visibility control separately. The [mounted layout regression](../../crates/cadio-app/tests/ui_ux/native_chrome.rs) exercises the same file and guards these workbench anchors. It also checks layout at multiple window sizes, document tabs in both themes and the single undo step after a dimension drag.

The workbench retains the native keyboard editor and the separate visibility hit target in the browser. The Inspector includes editable parameters, read-only binding expressions and document units. Bolted Flange exposes three binding expressions without a selection, which changes the positions of the lower Inspector sections in this comparison. The viewport uses nsh's premultiplied sRGB contract, with a colour-order test on each of the negotiated formats. Text rasterization, focus treatment and platform window decorations depend on the host. See [native desktop qualification](native-desktop.md) for graphics, installation and performance.

The first selected screenshot caught the label overlay after selection and the prior GPU frame before it showed the red Outer R arrow, blue Height arrow and selected edge. A repeat with the same packaged executable showed all three. In one timed X11 selection, the Outer R label was visible 87 ms after the command returned and the shaft first appeared at 1,131 ms. The capture script now checks the shaded model and the Outer R shaft pixels before accepting a Bolted Flange frame. The Height label still uses different placement. GPUI offsets it along the projected arrow direction and clamps it to the viewport. The nsh overlay uses a fixed offset from the arrow tip.

The nsh application bar adds Documents and Project… beside the tabs. The status strip shows updater information and renders its selection filter with a caption-size label. The duplicate revision was removed. GPUI displayed sketch point count and rebuild progress with a Stop control in the status strip. Those fields are absent from the nsh strip.

A separate [Undo and Redo capture](native-desktop/workbench/undo-redo-contrast.png) shows the nsh application bar before and after the disabled-state adjustment. Both icons now use the application's muted foreground when disabled and its primary foreground when enabled. On the same X11 display, the contrast of the strongest painted glyph pixel against the bar rose from 2.48:1 to 5.43:1 in dark mode and from 1.86:1 to 4.90:1 in light mode. The capture checked both buttons disabled, Undo alone enabled and Redo alone enabled in each theme.

To repeat the comparison on Linux with both executables:

```sh
dbus-run-session -- xvfb-run -a -s '-screen 0 1600x1000x24' \
  python3 scripts/tests/compare-native-workbench-linux.py \
  /path/to/gpui/cadio /path/to/nsh/cadio \
  examples/gallery/bolted_flange.cadio /path/to/comparison
```

The script saves full-resolution window captures, side-by-side previews and a JSON table of coordinates from the running processes.
