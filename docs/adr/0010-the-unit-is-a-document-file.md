# The unit is a document file, not a project

Cadio's unit of work is one document file. Not a folder, not a workspace, not a
project with a tree of sources. Everything a person opens, saves and shares is
that one file, and the multiplicity people usually need — many bodies in one
part — lives inside it rather than beside it.

## Context

The first version of the recent-documents list was a panel inside the document
browser, beside the bodies. It was wrong in three ways at once:

- **It reordered itself under the pointer.** Opening a document moved it to the
  top of the stored list, and the panel redrew from that list, so the row a
  person was about to press changed places as they pressed it.
- **It put application state in a document dock.** The browser shows what is in
  the document; "documents I opened earlier" outlives the document and belongs to
  the application.
- **It spent permanent space on a rare action.** Opening a document happens a few
  times per session; a permanent list is the wrong shape for it.

Code editors solve the same problem with a start surface when nothing is open,
"open recent" in a menu and the command palette, and a project switcher once
something is. But their unit is a **folder tree**: multi-file, multi-root,
dependencies, and a project file that describes them. Copying the affordances is
useful; copying the unit would import a whole abstraction Cadio does not have and
does not need yet.

## Decision

**A Cadio document is one file.** There is no project, workspace, folder tree,
multi-root or dependency graph, and none is introduced by this work.

- **Entry points, not a permanent list.** While the document is *new* — no
  bodies, no history, no path — the viewport centre carries a start surface: a new
  part, building a body, opening a document, and the few documents opened most
  recently. Saving it, adding a body or opening something takes the surface away;
  there is nothing left to start. After that the app bar's document name is the
  switcher, operable by pointer and by keyboard (arrows, enter, escape), and the
  command palette reaches both commands and documents.
- **Opening means opening.** "Open" takes a path as well as a recent document: a
  query that looks like one is offered as a file to open, so a document nobody has
  opened yet is reachable without a native dialog.
- **The rescue is about the last session.** Unsaved work is written as it is made,
  but the offer to recover it is shown only when such a file existed before this
  window opened — and saving the work ends the offer and removes the file.
- **Recency is data, and it is stored.** The list is ordered by when a document
  was last opened, and the order is read from a log that is appended on every
  open. A surface that lists documents — the picker, the palette, the app bar's
  menu — takes the order when it opens and keeps it, so an open cannot reorder a
  row under the pointer. The start card takes its order when it appears — at
  launch, and whenever a document becomes new again — and keeps it while it is up.
  An empty list is an order too: a card that appeared with nothing in it stays
  empty while other windows save, instead of filling itself under the pointer.
- **Switching documents is a document action.** It is a `doc.*` command, and it
  obeys the same rule as starting a new document: unsaved changes are refused
  with a way forward, and `discard: true` is how a person says they mean it.
- **Nothing opens by itself.** The application does not reopen the last document
  on launch. A document that appears without being asked for makes "did I save
  that?" unanswerable.
- **Recovery is a rescue, not a list entry.** When unsaved work exists it is one
  banner offering recover or discard, and it goes away when answered.

## Consequences

- Fewer concepts to explain: a person learns "a document" and "recently opened",
  not "a project that contains documents".
- The command palette carries the discoverability that a permanent list was
  trying to provide, and it serves the commands as well.
- Recent ordering is stored data rather than list position, so it can be tested
  and can survive a restart.
- Opening a dirty document now needs an explicit discard, which is one more step
  than before and is the point.
- A future multi-document container (an assembly of parts, a drawing of models)
  will have to decide whether it is a second file format or a folder. This ADR
  says only that it is not a project tree today.

## Alternatives rejected

- **A project/workspace model.** Imports folders, roots and dependencies to solve
  "which file do I open". The file picker and the recent list already solve that.
- **A permanent recent panel in the browser dock.** A rare action occupying
  permanent space, showing a list that mutates as it is used.
- **A welcome tab.** Tabs are a container abstraction; a single-document
  application does not have one, and the empty viewport is already the right
  place for a start surface.
- **Auto-opening the last document.** Convenient once, confusing every time the
  answer to "is my work saved" matters.
