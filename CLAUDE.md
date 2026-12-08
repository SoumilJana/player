# Project notes for Claude

Desktop music app in Rust, using Prism (`Prism-Fork-WebApp/`) as a read-only blueprint.

- Read first: `RULES.md` (rules every change must follow), `PLAN.md` (architecture and phases),
  `TECH-STACK-RESEARCH.md` (pinned crate versions), `PRISM-REFERENCE.md` (how Prism works and where to look).
- **Never modify `Prism-Fork-WebApp/`.** It is a reference only. Never open PRs or issues on Yigder/Prism for this project (RULES A10).
- **Where the code goes:** the app's work lives in this folder's own git repo (root `D:\Projects\PrismWebApp`). It is
  published to its own GitHub repository, **https://github.com/SoumilJana/player** (remote `origin`, public). Never push app work to the
  fork `SoumilJana/Prism-Fork-WebApp`, which stays only as the reference copy.
- Rust lives in `.toolchain/` (`RUSTUP_HOME` and `CARGO_HOME` point there).

## README phase log (required)
`README.md` is the public page for GitHub. Whenever a phase makes progress or finishes, update it: the phase table's
status, that phase's "What was done / What we achieved / Better or worse?" (with measured numbers against the RULES
targets), and the "Conclusion so far". Keep its unofficial notice and credits to Yigder (RULES A2, A5, A6).

## Session log (required)
At the end of every session, add an entry at the top of `SESSION-LOG.md` (newest first): the date, what was done,
the decisions made, and what's left open. Update the "Open" checklist of the previous entry when items get done.
