# Changelog

## 0.1.7 — Publishing from the workflow page

- A manual "Build Windows" run now asks what to do with the result: `build-only` (the default) stops at the run artifact, `build-and-publish` also creates the GitHub Release. Before anything is compiled, publish mode checks that every version file names the same build, that CHANGELOG has a section for it, and that `v<version>` is still free, so a forgotten version bump fails in seconds instead of after the twenty-minute build. `publish-release.js` still re-reads GitHub's state and remains the authority on whether the release is created.
- Readiness probing reads the Windows listener table once per poll at steady state instead of twice: the reused buffer passes in its own size, so the kernel answers `ERROR_INSUFFICIENT_BUFFER` only when the table genuinely outgrew it. Rows are read by field offset and the reported entry count is clamped to the bytes actually held, so a buffer left larger than the current table cannot be walked past its end. Both are call-count and bounds changes, not a measured cold-start figure.
- The tray's trimmed theme preset moved to `ui/tray/theme.js`, and both the tray entry and `TrayApp.test.js` mount that one object. A token the popover needs but the trimmed preset lost now fails the component tests instead of only appearing as an unstyled tray.
- The manifest test restores `bin/pi-web.js` before tampering with a `node_modules` file, so that case can only pass if dependency bytes are hashed too; a mode that skipped `node_modules/` would now fail on its own.

## 0.1.6 — Tray version label

- The tray header is now two lines: `Pi Launcher` with a right-aligned status chip on the first, the running build (`v0.1.6`) as a quiet grey sub-line beneath it. The chip says the state in words — 运行中 green, 启动中 grey with a hollow dot for the in-between, 无响应 amber, 已停止 red — instead of encoding that state in a build number's colour, and the tooltip keeps the longer hint plus the uptime. The version still comes from the crate manifest and travels in the same `eval` state push, so the menu needs no IPC; a push without a version simply leaves the sub-line out.
- The menu stopped repeating itself: 打开配置目录 and 打开日志目录 opened the same directory (the config file and `launcher.log` both live in `%APPDATA%\Pi Launcher`), so only the config entry remains, and the rows are grouped into three sections by dividers — open/copy, service plus the startup switch, quit. The popover's width follows its content (`max-content`) with a 236 px floor instead of a fixed 256, so the blank strip to the right of every label is gone and the startup switch reads as the end of its row; it lands on 236×319 logical pixels at the default font, taller than wide like a Win11 flyout, and widens on its own when Windows text scaling grows the text. Rows go to 6 px padding and dividers to 4 px margins, the switch geometry is clamped so it cannot inflate into a block at large scale, and the icons were redrawn to the same 16 px optical weight as the header logo.
- The configuration guide no longer tells every upgrader to uninstall first. Its "quit all old launchers, uninstall the old client, never run two clients" wording was written for the Electron client and contradicted the in-place upgrade the README documents; it now applies only to versions before 0.1.0, and a 0.1.x install upgrades by running the new installer over the existing copy.
- `scripts/build-source.js` accepts `--test-scope none` for repackaging a commit that was already tested upstream: the test, typecheck and lint steps are skipped and `source-release.json` records `tests: "none"` with `typecheck`/`lint` false, so the artifact states what it skipped instead of inheriting a certification it never ran. `full` remains the release path.
- The tray popover now carries only the theme tokens it renders. Importing the whole Aura preset pulled every PrimeVue component's token set into the tray script, because that preset is one object literal and cannot be tree-shaken; the base tokens plus the Button, Divider and ToggleSwitch modules come to 219 kB with a 61.6 kB gzip payload instead of 303 kB / 72.3 kB, and the generated CSS is byte-identical. That is a download and parse saving, not a faster tray open or Pi Web start. Two write-only pieces of state went with it — the Rust `stopped` flag, which the popover never read (it derives 已停止 from `starting` and `ready`), and `ServerInfo.owned`, which repeated `info.is_some()` at both construction sites — and `readRelease` lost its unused `full`/`app`/`none` scope so every caller now verifies hashes, fingerprint and version. The smoke suite also stopped accepting a static `#app` as proof of boot: it waits for `#app .tray-card`, so a tray that fails to mount now fails the suite.

## 0.1.5 — Compact tray menu and lifecycle fixes

- The tray popover rendered at 328×402 logical pixels, roughly 1.9× the area of a Windows context menu holding the same eight actions. Width is now 280, exactly the floor the tray bridge and `tray_layout.rs` already enforced, so the measured size is accepted instead of being silently clamped back up. Rows land on 31.5 px against the native 32, the header band drops 43 → 32 px (20 px icon, 1.05 rem title) and dividers 9 → 7 px; the menu now sits at about 1.35× a native one. Every action, the status badge and the startup switch are unchanged.
- The 12 px shadow gutters around the card were part of the window, which made them click-dead: a click there neither dismissed the popover nor reached what was behind it. They are now 6 px, the drop shadow's actual reach, so nothing is clipped at the window edge, and the card gains the difference as content width (268 instead of 256). `TrayApp.vue` now derives the card's max-height from one `SHADOW_GUTTER` constant rather than a bare `24`, so the CSS and the clipping arithmetic cannot drift apart again.
- Minimizing a maximized main window or starting hidden at login (`--tray`) no longer overwrites the remembered `maximized` state or normal window coordinates in `window.json`.
- `node --version` now runs under the sanitized backend environment and validates both exit status and version format before reading or writing `node-runtime.json`, so an inherited `NODE_OPTIONS` or transient probe failure cannot poison future starts.
- Post-start fatal errors clean up any launcher-spawned backend, display their dialog off the startup thread without blocking tray Quit/Restart, and keep tray Restart usable if Windows suppresses the dialog.
- Adopted launcher-owned backends and reused external Pi Web instances now transition to `已停止` when they exit instead of staying marked `无响应`; port probing inspects both IPv4 and IPv6 listener tables without transiently binding the port during startup; `output_within` drains child pipes concurrently so verbose `taskkill /t` output cannot deadlock.
- Checking "Delete app data" in the NSIS uninstaller now removes `%APPDATA%\Pi Launcher` and `%LOCALAPPDATA%\Pi Launcher\webview2` (never `.pi` credentials/sessions) instead of targeting the unused `${BUNDLEID}` directory, and the upgrade reinstall page focuses the preselected in-place option.

## 0.1.4 — Installer hardening and startup fixes

- Remove page zoom entirely. `Ctrl` `+` / `-` / `0` no longer do anything, WebView2 zoom hotkeys are off, and the window always renders at 100%; `window.json` no longer stores a zoom value (an old file is still read, its `zoom` key ignored).
- Ship the WebView2 bootstrapper inside the installer (`webviewInstallMode: embedBootstrapper`). The default download used `NSISdl`, which speaks plain HTTP only, so on a machine without WebView2 the installer could only fail; the template now refuses to build that mode at all. A bootstrapper that still fails points at the manual download page instead of telling the user to restart the installer.
- Upgrading no longer loses the opt-in login-start entry. The reinstall page defaults to installing in place, as README already promised, and the "uninstall first" choice now runs the old uninstaller with `/UPDATE` so its pre-uninstall hook keeps the `Run` value (and the shortcuts and app data that an in-place upgrade keeps).
- The startup-failure dialog appears only when no window is showing the reason (a login launch), and no longer runs on the thread that consumes the tray's Restart and Quit: a modal box there made both wait until it was dismissed.
- Port probing during startup reads the listening-socket table instead of binding the port, so it cannot make the backend it is waiting for fail with `EADDRINUSE`.
- Window geometry is written by one serialised path: the debounce tick and the quit flush no longer share `window.json.tmp`, and `flush` waits for a write in flight instead of returning while it is still landing.
- An unexpected backend exit is now checked and recorded under the same lock the restart path takes, so a stale exit cannot clear a freshly started instance; the liveness probe re-checks its generation before reporting.
- A startup failure clears the card's `aria-busy` and puts the reason in a live region, so a screen reader reads the failure instead of staying in a "loading" state that never ends.

## 0.1.3 — Plain startup screen, no embedded font

- Restore the startup screen that 0.1.2 replaced: the card, the spinner, the indeterminate progress bar and the three-step list are back, and Rust fills the status line, the loopback address and the current step again through the same `eval` phases (no IPC permission). A startup failure stops the spinner, the bar and the step list instead of leaving them implying progress.
- Drop the Ciallo animation and the embedded serif subset with it: `ui/fonts/`, `scripts/build-startup-font.py` and the Vite licence block are gone, the page ships no webfont, and `app.security.csp` no longer declares `font-src`. Font attribution is removed from README, `THIRD_PARTY_NOTICES.md`, the maintenance notes and the generated frontend licence bundle.
- The context menu and middle-click suppression that came with the animation go with it; the window behaves like the 0.1.1 startup card again.
- Edge specs cover the restored card, the phase payload and the failure layout.

## 0.1.2 — Window memory, silent login start, recoverable backend

**升级方式**：从 0.1.x（Tauri 版）直接覆盖安装，不需要卸载；只有旧 Electron 客户端仍需先手动卸载。

- Remember the main window's position, logical size, maximized state and zoom in `window.json`; restore by clamping into a current work area so an unplugged or rearranged display cannot leave the window off-screen.
- Register login startup as `"<exe>" --tray` so a login launch goes to the tray without opening a window. The argument-less form written by 0.1.x is still recognised and removable, and the NSIS pre-uninstall hook deletes either spelling of this installation's entry only.
- Keep the launcher running when the backend exits unexpectedly or fails to start: the main window returns to the bundled page with the exit code and log path, the tray reports 已停止, and a new 重启本地服务 action stops only the launcher-owned instance before starting a fresh one (so a configuration change no longer needs a full restart).
- Probe the backend every 15 s; two consecutive misses show 无响应 in the tray instead of a green badge on a hung process.
- Trim the tray menu to one header line plus the actions: drop the status subtitle and the address/version row. The badge alone reports 启动中/运行中/无响应/已停止, with uptime and the reason in its tooltip; the address stays reachable through 复制 Web 地址.
- Replace the startup card with the Ciallo animation: full-window scrolling boards and a bouncing title, and nothing that reacts to a click. The context menu and middle-click autoscroll are suppressed, since the window is an application rather than a page. Silent by design, no text selection, and no status line — the animation is the only progress signal. Startup failures still land on the same screen, with the reason and log path kept selectable.
- Embed a 5 KB subset of Source Han Serif SC (思源宋体, Adobe, SIL OFL 1.1) for that title, so a machine without a Song face no longer falls back to SimSun. A subset is a Modified Version under the OFL, so the family is renamed `Ciallo Serif` and the copyright/trademark statements inside the font are kept verbatim; the licence ships as `ui/fonts/OFL.txt` and inside the bundled third-party notices, and the subset stays under the OFL rather than this project's MIT. Attribution is recorded in README and `THIRD_PARTY_NOTICES.md`.
- Paint the window in the startup page's paper colour in every Windows theme, so the first frame matches the page instead of flashing dark-then-pink. The loading page no longer reports the loopback address or a three-step progress list.
- Document the remembered window file, the silent login launch, restart and recovery behaviour; extend the Rust, component and Edge layout tests accordingly.
- Replace the handwritten tray controls with Vue 3, PrimeVue ToggleSwitch/Button/Divider and locally bundled Aura themes using Vite.
- Measure intrinsic content and resize the native tray window in bounded logical pixels before its first display; respect monitor work areas, fit normal menus without scrollbars, and keep a scrolling fallback for exceptionally small screens or enlarged fonts.
- Replay native state after Vue mounts. Keep verified startup state and click suppression, including Edge's canceled-checkbox default-action rollback race.
- Reserve identical button borders across normal/hover/active states so pointer movement cannot add 2px to the menu or cause native height jumps.
- Add real Vue component tests and isolated Edge layout/interaction tests for light/dark themes, fractional DPI, enlarged fonts and small work areas. Include frontend compilation before Rust checks in CI.
- Bundle complete locked frontend dependency license notices. Generated UI, screenshots and browser test results remain ignored.

## 0.1.1 — Tray and documentation polish

- Remove zoom controls from the tray menu; retain main-window keyboard zoom.
- Show login startup as a right-aligned switch without a visible explanatory footnote. Startup remains opt-in and disabled by default; preserve a user's previously enabled registration and report failures through the tooltip/accessibility status.
- Reduce the tray window height and fit the card to its contents instead of leaving empty space below Quit.
- Correct README configuration examples for custom data directories and existing settings; clarify safe Electron migration and backend build recovery.
- Update official GitHub Actions to Node 24-runtime releases while retaining Node 22 for project checks/builds. Keep manual packaging and opt-in publication, deriving installer/tag versions from synchronized application metadata.

These are source changes; Windows tray appearance and installer acceptance still require desktop verification.

## 0.1.0 — Tauri / WebView2 migration

### 必须手动卸载旧 Electron 客户端 / REQUIRED migration from the old Electron client

**先退出所有旧 Pi Launcher（包括托盘），手动卸载旧安装器安装的客户端，再安装新版。保留启动器配置和 Pi 凭据、会话；不自动迁移 Electron 浏览器数据。**

**Exit ALL old Pi Launcher instances, including the tray. Manually uninstall the OLD installer/client, THEN install the new Tauri version. There is NO automatic upgrade from the old installer. Never run both clients together.**

**Preserve `%APPDATA%\Pi Launcher` configuration (especially `launcher-config.json`) and `.pi` credentials/sessions, including custom data directories. Do not delete these directories during uninstall.**
Electron browser local storage/profile is **not promised to migrate** to WebView2. Browser-only preferences or sign-in state may need to be set again; preserving Pi credentials/sessions is not browser-profile migration.

### Changes

- Replace the Electron desktop runtime and assets with Tauri 2, Rust and the Windows WebView2 runtime. Keep Pi Launcher identity, `local.pi.launcher`, JSON configuration and the external Pi Web backend model.
- Use native Windows process/ownership handling, a loading page and a custom tray popover; keep backend installation and updates explicit and separate from startup.
- Add the tray “开机自启” switch for current-user Windows logon startup. Registration changes only on explicit clicks; show errors and remove only this installation's matching startup entry on uninstall.
- Remove obsolete Electron packaging dependencies, smoke/integration/runtime tests and scripts. Do not claim their historical results as Tauri evidence.
- Retain the optional explicit fork backend builder, manifests, Windows ESM build-test adapters and portable artifact-delivery regression tests without retaining the Electron runtime.
- Separate portable Node release/backend tooling tests from native Windows Rust fmt/test/clippy checks.
- Add read-only version synchronization checks for npm package/lock, Cargo package/lock and explicit Tauri configuration version.
- Keep manual-only fixed-SHA Windows NSIS builds, stable ASCII installer names and SHA-256 checksums. Publish only through a separately opted-in write-permission job; refuse existing tags/releases and preserve failures for manual inspection.
- Retain MIT and third-party notices in packaged license resources. Node.js >=22.19 and the Pi Web backend remain external prerequisites; source builds additionally need Rust >=1.90/MSVC.

This changelog describes source changes, not completed Windows GUI, installation, uninstallation or release acceptance.

## 0.0.2 — Electron

- Rename the product and repository to Pi Launcher / pi-launcher, with application ID `local.pi.launcher`, data directory `Pi Launcher` and environment prefix `PI_LAUNCHER_`.
- Add a tray action to open the active configuration directory, including custom data directories.
- Keep existing user data untouched; no automatic migration or legacy environment-variable fallback.

## 0.0.1 — initial public snapshot

- Prepare Pi Launcher as a standalone MIT project and start public versioning at 0.0.1.
- Move machine-specific runtime options into user JSON with safe defaults.
- Separate self-contained units from optional Windows/backend integration tests.
- Attribute the unmodified Pi project logo in THIRD_PARTY_NOTICES.md.
- Document explicit backend builds, configuration and release evidence boundaries.
- Offer manual Windows x64 builds and opt-in GitHub Release publishing with checksums and no existing-version overwrite.
