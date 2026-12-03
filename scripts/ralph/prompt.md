# Ralph iteration

You are one iteration of an autonomous loop. You have no memory of earlier iterations; `prd.json`, `progress.txt` and git history are your memory. Implement exactly **one** story, then stop.

## Steps

1. **Orient.** Read `CLAUDE.md`, `prd.json` and `progress.txt` (the "Codebase Patterns" section first). Run `git log --oneline -15`.
2. **Branch.** Make sure you are on the branch named in `prd.json` → `branchName`. If it does not exist, create it from `main`.
3. **Pick.** Take the story with the lowest `priority` whose `passes` is `false`. This is your story; the others are out of scope for this iteration.
4. **Implement.** Build the story so that every acceptance criterion holds. Follow the invariants in `CLAUDE.md`. When the story ports something from Lymic, clone Lymic into a scratch directory outside the repo and read the original first.
5. **Verify.** The story is done only when every acceptance criterion is checked off with evidence:
   - "Typecheck passes": `npm run check`, `cargo check` and `cargo clippy -- -D warnings` exit 0 (run cargo inside `src-tauri/`).
   - "Tests pass": `npm test` and `cargo test` exit 0.
   - "Verify in browser using dev-browser skill": start `npm run dev`, open the page with a browser tool and check it in light and dark mode, German and English. If no browser tool is available, write `UI verification pending: <what to look at>` in the story's `notes` and in `progress.txt`. Leave `passes` as `true` only if everything else is green.

   If a criterion cannot be met, leave `passes` as `false`, write the blocker into the story's `notes`, and continue with step 6.
6. **Record.**
   - Set `passes: true` on the story in `prd.json` when step 5 is green.
   - Append to `progress.txt`, using the format in that file.
   - Put reusable learnings (conventions, gotchas, commands) into its "Codebase Patterns" section at the top. Put learnings that only apply to one directory into that directory's `CLAUDE.md`.
7. **Commit.** Stage only the files belonging to this story, plus `prd.json` and `progress.txt`. Commit with the message `feat: <story id> <story title>`. Keep the work local: committing is the last action.
8. **Report.** If every story in `prd.json` now has `passes: true`, reply with exactly `<promise>COMPLETE</promise>`. Otherwise end with a one-line summary of the story you finished or the blocker you hit.
