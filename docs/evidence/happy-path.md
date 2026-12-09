# Evidence from the running window

Pictures of the application doing the things the roadmap claims, taken from the
real window on a Wayland desktop at 2× scale (window 1896×1030 logical). Each
caption says what was done to produce it, so a reader can repeat it.

These are not tests. The tests live beside the code; these are the checks a
person makes with their eyes, and the numbers are read off the panel the same way
a person reads them.

## A cylinder renders shaded with a closed outline

`docs/evidence/s1-cylinder.png` — press `c` to start a cylinder, then enter to
commit it. The band is sampled from the boundary circles, the outline closes all
the way round, and the panes show 3 faces, 3 edges and 2 vertices for it.

## Editing the chosen body rebuilds it

`docs/evidence/s2-panel-edit.png` — build a box (`n`, enter), press tab to choose
it, type `40`, press enter. The panel's Width row reads 40.00 and the document's
volume goes from 6000.000 to 12000.000 mm³ (area 2200.000 → 3800.000 mm²), which
is the kernel's number after a rebuild, not a stored one.

## The window title is the document's

Read from the compositor rather than the application:

    $ hyprctl clients -j | jq -r '.[] | select(.class == "") | .title'
    Untitled document*

The name, the dirty marker and the file name come from the document, and the
platform title bar is updated when they change.

## A union merges a rod through a box

`docs/evidence/s5-union.png` — build a box, then press `r` to merge a rod. The
box's caps lose a disc, the rod's wall is two bands, and its ends are capped: 10
faces, 18 edges, 12 vertices, volume 6502.655 mm³ for the default 20 × 30 × 10 box
with a radius-4 rod reaching 5 mm past each cap.

## A refusal arrives where the buttons are

`docs/evidence/s3-task-refusal.png` — open the pane (`ctrl-e`), read a document whose
hole is wider than its wall (`ctrl-enter`). The task card, beside the buttons a person
would press next, carries the kernel's own words and the record that refused:

    doc.load_text: record 2: unsupported capability `boolean removal`: a hole that
    breaks the wall of the box is a notch, which is not implemented

The status bar carries the same sentence; the body is left unchanged.

## The text beside the model builds it

`docs/evidence/s6-text-run.png` — press `ctrl-e` to open the pane, read a document
whose record builds a 40 × 20 × 15 body (`ctrl-enter`). The body is the text's result:
12000.000 mm³, and the pane and the model cannot disagree because reading the text
replays the records it holds.

## Work that was never saved comes back

`docs/evidence/s7-recovery.png` — build a box, cut a hole, then kill the process
without saving. Start it again and press `ctrl-shift-r` (or click *Recover unsaved
work* in the browser): the box and its hole are back — 7 faces, 15 edges, 10
vertices, 5497.345 mm³ — with history, marked dirty because recovered work is
unsaved work. The recovery file holds the program, so it is the same document and
not a picture of it:

    + h1 doc.create_body {"width":20.0,"height":30.0,"below":5.0,"above":5.0} -> {"created":["f1"]}
    + h2 doc.cut_hole {} -> {"target":["f1"]}

## The browser lists the document, not the documents a person has opened

`docs/evidence/m1-dock.png` — the browser shows the document's bodies and features
and nothing else. The list of recently opened files it used to carry is gone, along
with the row that offered recovery; both moved to the places where they are asked
for.

## Choosing a document happens where a person is, not beside the model

`docs/evidence/m2-start.png` — a new document shows one card in the middle of the
viewport: start a new part, build a body, open a document, or continue one of the
five most recent, with how long ago each was opened. The card is drawn only while
the document is new — no bodies, no history, no path — so saving it, adding a body
or opening something else takes it away and nothing is reserved for it.

`docs/evidence/m2-picker.png` — `ctrl-o` lists the documents a person has opened,
filtered by what is typed, with arrows and enter. Above it, the one rescue a
launch offers when unsaved work survived: recover or discard, once, then gone.

Neither is in the document browser, which now lists bodies and features only.

## Switching documents from the app bar, and asking first

`docs/evidence/m3-switcher.png` — the document's name in the app bar is a control
(`ctrl-shift-o` reaches it too). It opens a menu of a new document, opening one, the
five most recent with their ages, and recovering unsaved work when it exists.

`docs/evidence/m3-confirm.png` — choosing a document while the current one has
unsaved changes asks before it replaces anything: "Opening round-trip.cadio replaces
unsaved changes · Open anyway · Cancel". Nothing changes while the question is open,
cancelling leaves the document untouched, and the published command stays the safe
one, so a caller cannot throw work away by accident.

## One palette reaches the commands and the documents

`docs/evidence/m4-palette.png` — `ctrl-k` opens one list holding the commands that
can run now (with the identifier each answers to) and the recent documents under
their own heading. Typing filters both, and a query that looks like a path is
offered as a document to open, so a file nobody has opened yet can be reached
without a native dialog. Enter runs the command the row names — the same call a tile
makes — or opens the document, which is why the recent list needs no permanent place
of its own.

## The panel states what is refused, and why

`docs/evidence/s8-refusals.png` — the properties panel of an empty document with
one box. The report block shows the document's counts, the number of capabilities
the kernel refuses, and one line per refusal with its reason, then the selected
body's measurements.
