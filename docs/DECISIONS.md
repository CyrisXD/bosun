# Decisions

Each entry: date, choice, why, how to change. Newest last.

## 2026-12-11 The plan is the process for this run
- Choice: follow `docs/PLAN.md` and its stop rules instead of the owner's usual build-review loop.
- Why: the run is unattended; the loop asks before merging, and the plan says never wait for a person.
- Change: run the review loop on any milestone afterwards.

## 2026-12-11 TypeScript 6, not 7
- Choice: pin `typescript@^6.0.3`.
- Why: `vue-tsc` 3.4 fails to start with TypeScript 7 (`ERR_PACKAGE_PATH_NOT_EXPORTED`).
- Change: bump when vue-tsc supports 7.

## 2026-12-11 electron-vite for the desktop build
- Choice: `electron-vite` builds main, preload and renderer. Packages `@bosun/client` and `@bosun/ui`
  are consumed as TypeScript source (no build step).
- Why: one config, fast dev, works with Playwright for Electron.
- Change: add a build step per package if they are ever published.

## 2026-12-11 Electron binary fetched by a script
- Choice: `scripts/ensure-electron.mjs` runs before `dev` and `e2e`.
- Why: pnpm 12 did not run Electron's install script here even with `allowBuilds`.
- Change: drop the script if a later pnpm runs it.

## 2026-12-11 `check` is `pnpm check`
- Choice: `scripts/check.sh`, not a justfile. `just` is not installed.
- Change: add a justfile that calls the same script.
