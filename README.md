# Rigview

A fast, open-source control panel for your PC: live system stats, disk usage, file search and cleanup, in one lightweight native app written in Rust.

![Rigview's Home page: softly lit tiles with processor and memory use, temperatures, drives, network and quick actions](docs/home.png)

## Download

Get `rigview-…-windows-x64.exe` from the [latest release](https://github.com/c00kiezz/rigview/releases/latest) and run it. There's nothing to install.

**"Windows protected your PC"?** Windows shows this for new apps that aren't code-signed yet. Click **More info**, then **Run anyway**. If you'd rather not, you can [build it yourself](#building-from-source) from this exact code.

Rigview runs on Windows 10 and 11.

## What it does

| Page | What it does |
|------|--------------|
| **Home** | A mosaic of live tiles: processor, memory, graphics, network, drives, temperatures (CPU temperature too, with [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) running), the busiest apps, quick actions, status and last restart |
| **Customize** (on Home) | Change Home while you look at it. Start from one of six setups, or drag, resize, add and remove tiles on a grid that keeps everything tidy. Show a tile as a number, graph, ring, bars or fill. Five sliders set the shape, spacing, color strength, number size and see-through, and there are five color sets, your own colors, or your theme's. The same panel holds the Windows quick actions, warning limits, themes, accent color, text size, compact layout, reduce motion and which pages show. Undo takes back any change to Home, and you can save your setups under a name and export them to a file for another PC |
| **Diagnose** | Pick what's bothering you (it's slow, slow to start, hot or loud, it crashes, low on space) and Rigview works out why: a busy app, full memory, a struggling or failing drive, heat, too many startup apps, crashes, broken drivers and more. Close an app, switch off startup apps, free up space or change the power plan right there, and Rigview checks again to show whether it helped. It also remembers when your PC struggled and which app was busiest, even from the tray (you can switch that off). Built-in checks, no AI |
| **Storage** | See what's using your disk (a whole drive in seconds), search every file by name, size, date and type, clean up duplicates, old installers and big forgotten files, and sort a messy Downloads folder |
| **Apps** | What's running grouped by app, with End task; switch startup apps on and off; every installed app with its size and Uninstall; and app updates in one click |
| **Health** | Whether your drives are healthy and your battery is worn, how long since the last restart, Windows updates waiting or needing a restart, and CPU, memory and temperature over the last 24 hours |
| **Tweaks** | Switch off Windows' tips, ads, tracking, web search, Copilot and Recall; tidy the taskbar and File Explorer; small speed-ups for gaming; pick a power plan; keep the PC awake; remove preinstalled apps. An **Advanced** tab adds in-depth speed tweaks (background services, search indexing, GPU scheduling, game priority, Memory integrity, animations, faster shut down) that each say what they cost and how risky they are, plus a restore point button. Every switch can be undone |
| **Quick actions** | Free up space in one click (temporary files, crash reports, browser and shader caches), one click to Windows settings (Wi-Fi, sound, power, display, apps), plus your own buttons for apps, folders and websites. Hide or reorder the Windows buttons, and rename, re-point, reorder and pick an icon for your own |
| **Settings** | Start with Windows, keep running in the tray, and a shortcut (Ctrl+Alt+R unless you pick another) to bring Rigview up from anywhere |

![Customizing Home: setups, mood sliders and colors beside the live tiles](docs/customize.png)

![Rigview's Storage page: the Windows folder broken down by size](docs/storage.png)

## Roadmap

- [x] **v0.1:** Home, Storage and Quick actions
- [x] **v0.2:** Apps & processes: what's running, what's heavy, and which apps start with Windows
- [x] **v0.3:** Better Storage: much faster scans with half the memory, remembers your last drive, tidy up Downloads
- [x] **v0.4:** Settings: theme, start with Windows, tray icon, alerts
- [x] **v0.5:** Apps+: installed apps with sizes and Uninstall, app updates, switch startup apps on and off
- [x] **v0.6:** Health: disk and battery health, 24-hour history of usage and temperatures, uptime and pending Windows updates
- [x] **v0.7:** Tweaks: privacy and debloat switches you can undo, power plan, keep awake, remove preinstalled apps
- [x] **v0.8:** Advanced tweaks: in-depth speed tweaks with risk levels, restore point, turn on every low-risk tweak at once
- [x] **v0.9:** Quick wins: free up space in one click, search filters (size, date, type), global hotkey
- [x] **v0.10:** Design overhaul: a calm Windows 11 look ([design system](https://claude.ai/artifact/FzwcBg3AEzvi4cAx4LM5G1))
  - [x] Four themes, each with its own colors and font, in light and dark
  - [x] Mica background, custom title bar and Windows 11 side rail
  - [x] Setting rows, live tiles and motion
  - [x] Every page redone, starting with Home
- [x] **v0.11:** Make it yours: set Rigview up the way you like
  - [x] Accent color, text size, compact layout and reduce motion
  - [x] Show, hide and reorder pages and Home tiles, and pick the start page
  - [x] Customize Quick actions: hide Windows buttons, rename, reorder and pick icons for yours
  - [x] Your own alert limits and shortcut
  - [x] Profiles you can switch between, export and import
- [x] **v0.12:** Mosaic: a new Home you shape yourself
  - [x] Tiles you drag, resize, add and remove on a tidy grid, with undo
  - [x] Six ready-made setups, five color sets, five tile styles and mood sliders
  - [x] One Customize panel for the look, tiles, buttons, warnings, themes, pages and saved setups
- [x] **v0.13:** Diagnose: Rigview works out why your PC is slow, hot or crashing by itself, with no AI and no API key
- [ ] Later: macOS and Linux

Windows comes first. The code keeps Windows-only parts separate so other platforms can be added.

## Promises

- **No telemetry.** Rigview never phones home.
- **Your files are never deleted for good.** Files you clean up go to the Recycle Bin, and you see the list first. Emptying the Recycle Bin always asks. Free up space only deletes temporary files and caches that Windows and apps make again, and shows how much each one holds first.
- **No surprise system changes.** Anything that changes Windows asks you first, and nothing runs as admin unless you choose to.
- **No AI needed.** Diagnose uses fixed checks that run on your PC, and says so when it can't read something.

## Building from source

You need [Rust](https://rustup.rs).

```sh
git clone https://github.com/c00kiezz/rigview
cd rigview
cargo run --release
```

## Thanks

The Tweaks page uses the settings and Windows defaults documented by [Win11Debloat](https://github.com/Raphire/Win11Debloat) and [winutil](https://github.com/ChrisTitusTech/winutil), both MIT licensed. Rigview has its own implementation and is not affiliated with either.

The Graphite, Midnight and Sand themes use [Inter](https://github.com/rsms/inter), [Manrope](https://github.com/googlefonts/manrope) and [IBM Plex Sans](https://github.com/IBM/plex), all under the SIL Open Font License 1.1 (see [assets/fonts](assets/fonts)).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution you submit for inclusion in Rigview shall be dual licensed as above, without any additional terms or conditions.
