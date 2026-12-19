# Wrapped 0.1.1

Wrapped's local-only desktop app for macOS and Windows. This release adds official Wrapped branding and platform icons, macOS menu bar icon controls, Kimi Code token usage tracking, manual update checks with browser fallback and rate-limit handling, a Settings scrolling fix, macOS packaging improvements, and a dependency security fix.

## Added

- **Official Wrapped branding and application icons.** Normalized master brand marks (`assets/branding/`) and a reproducible icon generator (`scripts/generate-icons.py`) produce multi-resolution macOS `.icns` icons and menu bar template images, Windows `.ico` icons (embedded in `Wrapped.exe`, `wrapped-collector.exe`, and `wrapped-dashboard.exe`) and light/dark theme-aware tray icons, and compact dashboard header marks and favicon, alongside [TRADEMARKS.md](https://github.com/Peaperfish/wrapped/blob/main/TRADEMARKS.md).
- **macOS menu bar icon visibility and leftmost positioning.** Added a **Show menu bar icon** toggle in **Settings → General** (macOS only; `menu_bar.show_icon`). While the icon is hidden, Wrapped keeps recording in the background and can be reopened from Spotlight or `~/Applications`. On first run, the macOS status item seeds a leftmost preferred position via `NSStatusItem.autosaveName` without overwriting any manual ⌘-drag placement, and preserves that saved position when the icon is hidden and shown again.
- **Kimi Code token usage tracking.** The AI usage collector now reads local Kimi Code CLI session logs (`$KIMI_CODE_HOME` or `~/.kimi-code` on macOS / `%USERPROFILE%\.kimi-code` on Windows), including subagent `wire.jsonl` logs and project folder names mapped from `session_index.jsonl`, with per-request input, output, cache read, and cache write token counts and deduplication across repeated or forked entries.
- **Manual update checking and browser fallback.** Added **Check for Updates** and an always-available **View Releases** button alongside the installed version and build in **Settings → General** (macOS and Windows). Pressing **Check for Updates** sends a single read-only HTTPS GET request to `https://api.github.com/repos/Peaperfish/wrapped/releases/latest` with a `Wrapped/<version>` user agent and standard GitHub API headers; no activity data, identifiers, or telemetry are sent, and Wrapped never checks automatically, downloads binaries, or installs updates. **View Release** and **View Releases** open validated official `Peaperfish/wrapped` GitHub release pages in your default browser.

## Changed

- **Rate-limit handling for manual update checks.** Detects GitHub API HTTP `429` and rate-limit `403` responses (using `Retry-After`, `x-ratelimit-remaining`/`x-ratelimit-reset`, or error payload text), displays when the limit resets when known, and applies a session-scoped cooldown in the dashboard so repeated clicks before the reset do not send extra HTTP requests while **View Releases** remains available.
- **macOS installation improvements.** `scripts/macos/bundle.sh` now bundles `icon.icns` and sets `CFBundleIconFile` on both the outer `Wrapped.app` and the nested `Wrapped Dashboard.app`. `scripts/macos/install.sh` verifies icon resources and `CFBundleIconFile` on both bundles before performing the atomic swap and re-registers both bundles with Launch Services (`lsregister -f`) after installation.
- **Release and platform documentation.** Added the post-0.1.0 roadmap (`docs/ROADMAP.md`) and updated `README.md` and `docs/MILESTONE9.md` with first-launch, platform support, and branding details.

## Fixed

- **Settings dialog scrolling.** Fixed CSS grid and flex sizing (`grid-template-rows: minmax(0, 1fr)` and `min-height: 0`) in the Settings modal so both the sidebar navigation and section content scroll cleanly when a section exceeds the dialog height.
- **Dependency security fix.** Updated `cookie` from `0.18.2` to `0.18.3` in `Cargo.lock` to resolve CVE-2026-140014.

## Downloads

| File | For |
|---|---|
| `wrapped-0.1.1-macos-arm64.zip` | macOS 13 or later, Apple Silicon (M-series) |
| `wrapped-0.1.1-windows-x64.zip` | Windows 10 and 11, 64-bit (x64), with the Microsoft Edge WebView2 Runtime |
| `SHA256SUMS.txt` | SHA-256 checksums of the files above |

## Checking the downloads

`SHA256SUMS.txt` lists the SHA-256 checksum of each file. To check a download, run `shasum -a 256 -c SHA256SUMS.txt --ignore-missing` on macOS, or `Get-FileHash <file>` in PowerShell on Windows, and compare the result with the line for that file.

## Running the unsigned apps and upgrading

Wrapped isn't signed with an Apple Developer ID / notarized or Authenticode-signed for Windows yet, so both systems may warn you the first time you open it.

**macOS (first launch):** Extract the ZIP, move `Wrapped.app` to `~/Applications`, and open it from Finder. The first time, right-click (or Control-click) `Wrapped.app` and choose **Open**, then **Open** again. On macOS 15 and later that no longer works: try to open Wrapped once, then go to **System Settings → Privacy & Security**, scroll down to the message about Wrapped and click **Open Anyway**. Choose which collectors to enable in the setup checklist, then select **Start recording**. Use the Wrapped menu bar icon to open the dashboard.

**macOS (upgrading from 0.1.0):** Quit Wrapped from the menu bar icon (so buffered activity flushes cleanly), replace `~/Applications/Wrapped.app` with the new `Wrapped.app`, and open it. Keeping the same path and bundle identifier preserves your recorded database (`~/Library/Application Support/Wrapped/wrapped.db`), settings, and Launch at login registration.

**Windows (first launch):** Extract the whole ZIP into a folder you plan to keep (for example `%LOCALAPPDATA%\Programs\Wrapped`), keeping all extracted files together (`Wrapped.exe`, `wrapped-collector.exe`, `wrapped-dashboard.exe`, and `WebView2Loader.dll` if present), then run `Wrapped.exe`. If Microsoft Defender SmartScreen says "Windows protected your PC", click **More info → Run anyway**. If Smart App Control is on (Windows 11), it blocks unsigned apps and there is no way to allow just Wrapped. Choose which collectors to enable in the setup checklist, then select **Start recording**, and use the system tray icon to reopen the dashboard.

**Windows (upgrading from 0.1.0):** Quit Wrapped from the system tray (or run `.\wrapped-collector.exe ctl shutdown`), extract the new ZIP over your existing installation folder (or into a new folder), and run `Wrapped.exe`. Your recorded database and settings in `%LOCALAPPDATA%\Wrapped\wrapped.db` are preserved. If you move the installation to a different folder, re-enable Launch at login so the startup entry points to the new path.

## Known limits

- The macOS bundle is ad hoc signed and has not been notarized, and Windows executables are unsigned, so macOS Gatekeeper and Windows SmartScreen may warn on first launch (and Windows 11 Smart App Control blocks unsigned apps).
- macOS downloads are built for Apple Silicon (`arm64`) only; Intel Macs are not packaged.
- Drive Health is available on macOS only and requires an existing `smartctl` installation from smartmontools. Windows Drive Health remains deferred until it can run without administrator privileges.
- On Windows, temperature, fan speed, compressed memory, memory pressure, and swap readings are not available in **Now**.
- Among AI usage sources, Claude Code, Codex CLI, Google Antigravity, and Kimi Code CLI have been verified against real local logs; Copilot CLI, Gemini CLI, Cursor CLI, and opencode remain untested against real logs (see [docs/AI_SOURCES.md](https://github.com/Peaperfish/wrapped/blob/main/docs/AI_SOURCES.md)).
- Manual update checks never download or install updates automatically; upgrading requires downloading the new ZIP from GitHub Releases.
- Native Windows packaging, smoke tests, and interactive desktop checks for 0.1.1 require a Windows CI runner or Windows machine and are not run during macOS release preparation.

## Coming next

What is planned is tracked in the [roadmap](https://github.com/Peaperfish/wrapped/blob/main/docs/ROADMAP.md), including previous-period comparisons on Overview (0.2.0) and a previous-period comparison slide in Recaps (0.3.0).

## Licences

Wrapped's source code is dual-licensed under the [Apache License, Version 2.0](https://github.com/Peaperfish/wrapped/blob/main/LICENSE-APACHE) and the [MIT License](https://github.com/Peaperfish/wrapped/blob/main/LICENSE-MIT), at your option. The Wrapped name and brand assets are subject to [TRADEMARKS.md](https://github.com/Peaperfish/wrapped/blob/main/TRADEMARKS.md).

## Learn more

See the [project README](https://github.com/Peaperfish/wrapped), [design notes](https://github.com/Peaperfish/wrapped/blob/main/docs/DESIGN.md), [Windows setup and validation](https://github.com/Peaperfish/wrapped/blob/main/docs/MILESTONE9.md), or [report an issue](https://github.com/Peaperfish/wrapped/issues).
