<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/branding/logo-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/branding/logo-light.png">
  <img alt="Wrapped logo" src="assets/branding/logo-light.png" width="88">
</picture>

# Wrapped

Wrapped is a local-only desktop app that shows how you spend time on your computer, displays live hardware stats, and turns your activity into recaps.

**Download [Wrapped 0.1.0](https://github.com/Peaperfish/wrapped/releases/tag/v0.1.0).** Choose the ZIP for your operating system and processor. The release page also includes SHA-256 checksums.

## Download and launch

| Platform | Download | Requirements |
| --- | --- | --- |
| macOS | `wrapped-0.1.0-macos-arm64.zip` | Apple Silicon (M-series) and macOS 13 or later |
| Windows | `wrapped-0.1.0-windows-x64.zip` | Windows 10 or 11 on x64 and the Microsoft Edge WebView2 Runtime |

**macOS.** Extract the ZIP, move `Wrapped.app` to `~/Applications`, and open it from Finder. Use the Wrapped menu bar icon to open the dashboard. The app is ad hoc signed and the release has no notarization.

**Windows.** Extract the entire ZIP into a folder you plan to keep, such as `%LOCALAPPDATA%\Programs\Wrapped`. Keep the extracted files together and run `Wrapped.exe`. Use the Wrapped icon in the system tray to reopen the dashboard.

On first launch, choose which collectors to enable in the setup checklist, then select **Start recording**.

## What shipped in 0.1.0

- **Overview** shows screen time, top apps, and daily activity. Pick a preset or custom date range and explore the year heatmap.
- **Now** shows live CPU, memory, disk, network, and other readings exposed by your hardware. The live readings stay in memory while the tab is visible.
- **Recaps** turns weekly, monthly, and yearly activity into story slides. Export individual slides as 1080 × 1920 portrait PNGs or opt in to recap notifications in Settings.
- **Drive Health** is an opt-in macOS collector for supported internal NVMe drives. It uses an existing `smartctl` installation from smartmontools.

The Windows build and smoke tests passed in native Windows CI, and 0.1.0 passed a manual check in Parallels. Brian Wang also completed a check on a physical Windows PC. Windows Drive Health remains deferred. See [Windows setup and validation](docs/MILESTONE9.md).

## Privacy

Activity data is stored in a SQLite database on your device. Wrapped has no accounts, cloud sync, uploads, or telemetry. It does not record keystrokes, clipboard contents, screenshots, or URLs.

Choose what to collect during setup or in Settings. You can pause collection from the menu bar or system tray, exclude apps, and export your data as JSON or CSV or delete it from Settings.

The only network request Wrapped can make is a manual update check when you press **Check for Updates** in **Settings → General**. That sends a single read-only HTTPS GET request to the official GitHub Releases API (`https://api.github.com/repos/Peaperfish/wrapped/releases/latest`) with a `Wrapped/<version>` user agent and standard GitHub API headers. No activity data, identifiers, or telemetry are sent, and Wrapped never checks automatically, downloads binaries, or installs updates. If an update is available, **View Release** opens the official `Peaperfish/wrapped` GitHub release page in your default browser.

## Roadmap

See the [roadmap and project history](docs/ROADMAP.md) for the proposed releases and original milestones. For background on the project, see the [design notes](docs/DESIGN.md).

## Build from source

For Windows, see the [PowerShell build and launch instructions](docs/MILESTONE9.md#build-and-launch). The macOS commands below require Rust stable (via rustup) and macOS 13+.

```sh
cargo build --release -p wrapped-collector
./target/release/wrapped-collector            # tray icon; records to ~/Library/Application Support/Wrapped
./target/release/wrapped-collector help       # CLI: settings, stats, sessions, export
```

To install with launch at login, see [the collector setup instructions](docs/MILESTONE1.md#install-with-launch-at-login).

The dashboard (`dashboard/`, Tauri + Svelte) also needs Node.js 20.19+. See the [dashboard development instructions](docs/MILESTONE5.md#develop).

To try the Milestone 0 spike (macOS only), see the [spike README](spikes/README.md).

## Branding and icons

Normalized high-resolution master brand assets live in `assets/branding/` (not copied into release packages):

- `assets/branding/logo-dark.png` and `assets/branding/logo-light.png` (`1024×720`): full-colour ribbon W marks for dark and light backgrounds.
- `assets/branding/logo-monochrome.png` (`1024×720`): simplified monochrome mark for menu bar and system tray icons.
- `assets/branding/macos-app-icon.png` (`1024×1024`): macOS squircle application icon master.
- `assets/branding/windows-app-icon.png` (`1024×1024`): Windows rounded-square application icon master.

All derived platform assets — multi-resolution `dashboard/icons/icon.icns` and `dashboard/icons/icon.ico`, Tauri PNG icons, macOS menu bar template images (`crates/collector/assets/macos/`), Windows theme-aware tray icons (`crates/collector/assets/windows/`), and compact dashboard UI marks (`dashboard/ui/src/assets/` and `dashboard/ui/public/favicon.png`) — are generated reproducibly with Python 3 standard library only:

```sh
python3 scripts/generate-icons.py
```

To re-normalize from raw exported PNGs into `assets/branding/` and regenerate all derived assets, pass `--import-sources <folder>`. See [TRADEMARKS.md](TRADEMARKS.md) for branding and trademark guidelines.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Please also read the [Code of Conduct](CODE_OF_CONDUCT.md), [Security policy](SECURITY.md), and [Trademarks and Branding Policy](TRADEMARKS.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/license/mit>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
