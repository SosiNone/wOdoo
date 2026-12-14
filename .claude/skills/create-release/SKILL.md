---
name: create-release
description: Create and publish a wOdoo GitHub release when the user says "create a release" (optionally with a version, such as "create a release v0.7.0"), or stop at a verified, unpublished draft for "create a draft release". Also use to resume a release the user asked for. Ordinary feature work, version bumps and work on the release tooling do not authorize a release.
---

# Create a wOdoo release

A release is what colleagues install and what every installed copy updates to:

1. You prepare the version on main: version number, dated CHANGELOG section, local checks.
2. Pushing an annotated `vX.Y.Z` tag runs `.github/workflows/release.yml`. It builds the
   Velopack package on `windows-latest` and creates a **draft** release. It never publishes.
3. You download and verify the draft, then publish it.

Publishing makes it the latest release. The README's `releases/latest/download/wOdoo-Setup.exe`
link then serves it, and installed copies download it within 6 hours (or at their next start) and
install it when wOdoo restarts. Drafts and prereleases never reach installed copies.

The mechanics live in `scripts/release.ps1`, wrapped by `task release-*`. Follow AGENTS.md and
the repository's Git rules throughout.

## 1. Authorization

- **"create a release"** authorizes every step below through publication, with no second
  confirmation.
- **"create a draft release"** stops after step 7 with a verified draft. Publishing it later
  needs a new request.
- A version the user names ("create a release v0.7.0") wins over your own choice in step 3.
- Loading this skill, or being asked to prepare or test a release, authorizes no push, tag or
  GitHub release. Never start a release from ordinary development work.

## 2. Preflight

Stop and report instead of working around any of these:

- `git remote get-url origin` is `https://github.com/SosiNone/wOdoo`, and
  `gh repo view SosiNone/wOdoo --json visibility,viewerPermission` shows `PUBLIC` and write
  access. The download link and the updater use unauthenticated GitHub URLs, so a private
  repository breaks installs and updates.
- `cargo`, `task`, `pwsh`, `dotnet` and `cargo about --version` (0.9.3, installed with
  `cargo install cargo-about --locked --version 0.9.3 --features cli`) work, and
  `dotnet tool restore` succeeds.
- Fetch without force: `git fetch origin main --tags`.
- The primary checkout (the first entry of `git worktree list`) is on `main`, has no
  uncommitted changes, and has not diverged from `origin/main`. Never reset, stash or commit
  someone else's changes to make it so.
- Read the existing releases, drafts included: `gh release list --limit 20`. A draft or tag for
  the version you are about to choose means resuming (step 9), not starting over.

## 3. Pick the version

Read the package version with `cargo metadata --no-deps --format-version 1` (package `wodoo`).

1. A version the user named wins. It must be greater than the last released version.
2. If `vX.Y.Z` for the current package version has no tag and no release, **release it as is**.
   This is the usual case, because AGENTS.md bumps the version with every task.
3. Otherwise, look at `git log --oneline --no-merges <last-tag>..origin/main`. With no commits,
   say there is nothing to release and stop. With commits, bump: patch for fixes and
   refinements, minor for new features. Bump the major version only when the user asks
   (AGENTS.md).

State the version in a progress update and continue.

## 4. Prepare

Work on a branch from `origin/main` (your worktree, or a new branch in a linked worktree).

- If step 3 bumped the version, set it in `Cargo.toml` and update the lockfile with
  `cargo update -w --offline`.
- Add one dated section to `CHANGELOG.md`, below the header paragraph and above older sections:
  `## X.Y.Z - YYYY-MM-DD` (today's date), then bullets. Write them for colleagues who use the
  app, not for developers: what they will notice, in plain words, with no commit hashes, file
  names or internal names. Base them on `git log <last-tag>..` and the diffs. For the first
  release, summarize what the app does (README's feature list) instead of listing commits.
  The release notes on GitHub are this section plus a fixed install footer and disclaimer.
- Run, and fix anything that fails before going on:
  `task check`, `task release-tools-check`, `task release-package`, `task release-verify`.
- Commit only the release changes as `Release vX.Y.Z`, with the attribution line the
  repository asks for.

## 5. Ship

From the primary checkout:

```powershell
git -C <primary> merge --ff-only <release-branch>
git -C <primary> push origin main
git -C <primary> tag -a vX.Y.Z -m "Release vX.Y.Z" <release-commit>
git -C <primary> push origin vX.Y.Z
```

Push the tag by name: never `--tags`, never force. If main moved on in the meantime and the
merge is not a fast-forward, stop: rebase the release branch onto the new `origin/main`, rerun
step 4's checks, and try again. Then, from a checkout at the release commit, run
`git fetch origin main` and `task release-validate -- -Tag vX.Y.Z -RequireMain`.

## 6. Watch the workflow

Find the run for this tag and commit:

```powershell
gh run list --workflow release.yml --event push --commit <release-commit> --json databaseId,headBranch,status,conclusion,url
```

The `headBranch` must be `vX.Y.Z`. A cold build takes about 25 to 40 minutes. Run
`gh run watch <id> --exit-status` in the background, and read the outcome with
`gh run view <id>`, not from the watch command's exit code. If the run fails, read the
failed step's log (`gh run view <id> --log-failed`) and report the step and the run URL. Do not
publish, and never move or delete the tag to fix code: a fix ships as a new patch version.

## 7. Verify the draft

```powershell
gh release view vX.Y.Z --json tagName,isDraft,isPrerelease,targetCommitish,body,assets,url
```

Require all of these:

- It is a draft, and `targetCommitish` is the full release commit.
- The body is the CHANGELOG section followed by the install footer and the disclaimer.
- The assets are exactly `wOdoo-Setup.exe`, `wOdoo-Portable.exe`,
  `wOdooApp-X.Y.Z-full.nupkg`, `releases.win.json` and `SHA256SUMS.txt`.

Download them into a fresh folder and verify them from a checkout at the tagged commit:

```powershell
gh release download vX.Y.Z --dir target/release-download/vX.Y.Z
task release-verify -- -Tag vX.Y.Z -Directory target/release-download/vX.Y.Z
```

This checks the checksums, the update feed and the version of the packaged `wodoo.exe`. Where
the release lists a `digest` for an asset, it must equal the downloaded file's SHA-256. Do not
publish if anything is missing or does not match.

For "create a draft release", stop here and return the draft URL.

## 8. Publish

```powershell
gh release edit vX.Y.Z --draft=false --prerelease=false --latest=true
```

For a prerelease version (`X.Y.Z-something`), use `--prerelease=true --latest=false`
instead.

Re-read the release to confirm it is published. Then confirm that
`https://github.com/SosiNone/wOdoo/releases/latest/download/releases.win.json` lists X.Y.Z
(skip this for a prerelease). Report:

- the release URL and version;
- the install link `https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Setup.exe`;
- the portable link `https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Portable.exe`, which doesn't update itself;
- that installed copies download the update within 6 hours or at their next start, and install it
  when wOdoo restarts or the user chooses **Restart to update** in Settings → About.

## 9. Resume and failures

- Inspect remote state before retrying anything. A matching published release means the work
  is done: return its URL and change nothing.
- An existing tag must point at the intended release commit, which has the dated changelog
  section. Reuse its workflow run instead of pushing anything again.
- A matching draft can be finished from step 7. If its workflow run failed, rerun it once with
  `gh run rerun <id> --failed`. The draft job replaces assets only while the draft matches the
  commit and notes. If the rerun fails too, stop and report.
- Never delete or move a version tag, overwrite a published release's assets, or delete a draft
  that does not match. Report it to the user instead.
- If you are interrupted, report the version, the release commit, whether the tag is pushed,
  the workflow run and the draft URL.
- An earlier draft-only request does not authorize publishing when you resume.
