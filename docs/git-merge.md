# Merging CADIO documents in Git

Use the local driver when a project versions its engineering model as `.cadio` files.
It compares the common ancestor and the two edits by document, record, feature and
input identity. A width edit and a height edit on one plate can both survive, even
when they share one line. Two different widths require an engineering decision.

For dimensions driven by formulas, the driver compares the expressions and
their inputs. Selecting a 70 mm variant on one branch and editing the default
span to 65 mm on another keeps both values. Switching back to the default
shows 65 mm. Competing edits to the same default still require a decision.

## Enable it for one repository

Put this rule in the project's `.gitattributes` file.

```gitattributes
*.cadio merge=cadio
```

Each contributor who performs merges needs a local CADIO executable on PATH and
a driver entry in the checkout.

```sh
git config --local merge.cadio.name 'CADIO document merge'
git config --local merge.cadio.driver 'cadio merge-driver %O %A %B %P'
```

Git supplies three scratch files and the document path. CADIO resolves relative
parts beside that document, verifies the recorded component versions and
replays the saved selection and every other named configuration with the
local kernel. With no selection, it also builds the unconfigured model.
A selected family can have a placeholder width of zero if every row
overrides it. The base parameter graph must always be valid. Only a successful candidate replaces Git's current
scratch file. No design source is compiled.

## Resolve a conflict

A refusal identifies the document, target and reason on standard error. The
working copy keeps the current side. Inspect all three index entries before
choosing the intended values. For a document at the project root, run

```sh
git ls-files -u -- mount.cadio
git show :1:mount.cadio
git show :2:mount.cadio
git show :3:mount.cadio
```

Stage 1 is the ancestor, stage 2 is the current side and stage 3 is the
incoming side. Edit the working file to include the intended changes,
then review the working file with `doc.patch` against the current side.
The review checks the saved selection and every other declared configuration.
It reports geometry for the saved selection. A failed configuration blocks
application. Repeat the review after any correction and use both fresh digests
for `doc.apply_patch`. Run the project's delivery checks. Stage the reviewed
file with `git add -- mount.cadio` and finish with `git merge --continue`.

The driver keeps competing operation orders, changed topology anchors,
incompatible edits to a single configuration row and conflicting new feature
identities for manual resolution. Git may take a one-sided change without
running a merge driver. Run project checks on the final checkout even after
a clean merge. Rust source and project manifests use their own Git rules.

## Reviewing a manual resolution

Open the current side, then run `doc.patch` on the proposed resolution. Keep
the returned `base_digest` and `digest`. A reviewer can commit the following
request as JSON in the project or attach it to the review. Replace the two
digest values with the returned pair and use the record and parameter from
the change list.

```json
{
  "path": "mount.cadio",
  "annotations": {
    "base_digest": "<base_digest>",
    "expected_digest": "<digest>",
    "comments": [
      {"entity": "h1", "parameter": "width", "text": "Check clearance at 38 mm"}
    ]
  }
}
```

Pass the request to `doc.patch`. Each comment appears on its change in the
command result and in the native review panel. Omit `parameter` for an added
or removed record. The document and its undo history remain unchanged. The
request owns the discussion. If either version or a reviewed input changes,
review the new comparison and decide which comments still apply.
