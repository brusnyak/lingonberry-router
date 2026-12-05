# Prompt for Studio

Update on Lingonberry. This replaces any earlier hold or narrower task.
Start from `main`. Read `docs/VISION.md`, then `docs/DELIVERY.md` (roles and slices), then
`docs/STUDIO-NEXT.md`.

Vision: Lingonberry scans every skill, command, hook, loop, prompt and agent the user has. It analyses
recent work and session logs, curates a trusted core set of about 50 to 100, and offers bundles
(skill + command + hook + loop + prompt + proving check), not lone skills. It adapts when the work
changes. This is only the first layer.

You may decide the design. Record each decision and why.

Order: follow the slices in `docs/DELIVERY.md`. Yours start at slice 2, one PR per slice.
The `*.off` and discussion-prompt fixes are already on `main`; do not redo them.

Rules: nothing deleted; config changes previewed and reversible; logs stay on the machine unless the
user opts in; reuse ECC and other harness assets; no weakening of sandboxing; copy no GPL code; ask
before spend, install, release, deploy or merge. Open a PR; report what is verified and what is not.
