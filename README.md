<p align="center">
  <img src="src/assets/thamrai-mark.svg" alt="" width="96" height="96">
</p>

<h1 align="center">Thamrai</h1>

<p align="center">See where your time on the computer goes.<br>Private, lightweight, and entirely on your own PC.</p>

<p align="center"><a href="https://github.com/prompiriyag/Thamrai/releases/latest"><strong>Download for Windows</strong></a></p>

---

Thamrai quietly notes which program you are using, then shows you your day, your weeks and your habits in clear, detailed pages. It lives in the tray, starts with Windows if you like, and never connects to the internet.

![The Today page: the day's total, time by category, and the whole day on one timeline](docs/screenshots/today.png)

## Features

- **Today** — your whole day on one timeline, session by session, with time per program and per category, your focus sessions, when you started, and how today compares with a usual day.
- **Trends** — week, month and year views with daily totals by category, a calendar heatmap, and a comparison with the period before.
- **Year in Review** — your year in one page: total time, top programs, busiest month and day, peak hour and focus time.
- **Patterns** — when you use the computer across the week, your usual start and end of day, how often you switch programs, and your records.
- **Apps** — every program Thamrai has seen, with its own history. Put each one in a category (Work, Study, Entertainment, Social, Browser, Other) or tell Thamrai not to track it.
- **Always at hand** — hover the tray icon for today's total; click it to open the window.
- **Light** — tracking runs in the background with a small footprint. Closing the window frees the memory it used, and tracking carries on.

![The Trends page for a year: totals, the busiest month, and every day of the year as a heatmap](docs/screenshots/trends-year.png)

<sub>Screenshots show sample data.</sub>

## Private by design

- Everything stays on your PC, in `%LOCALAPPDATA%\app.thamrai.desktop`. Nothing is uploaded, synced or shared: Thamrai has no network features at all, and works the same with no internet connection.
- The window is drawn by Microsoft WebView2, part of Windows, which may contact Microsoft on its own while the window is open. Thamrai switches off WebView2's updates and background features to keep this to a minimum, and none of your usage data is passed to it. With the window closed, nothing runs but Thamrai itself.
- Only program names and times are stored. Window titles, documents and websites are never recorded.
- No account, no analytics, no telemetry.
- You decide what stays: delete any month, any year, or everything from Settings.

## Install

1. Download **`Thamrai_<version>_x64-setup.exe`** from the [latest release](https://github.com/prompiriyag/Thamrai/releases/latest).
2. Run it. The installer is not code-signed, so Windows SmartScreen may show "Windows protected your PC". Choose **More info**, then **Run anyway**.
3. Thamrai installs for your user only, with no administrator rights needed, and appears in the Start menu.

Requires Windows 10 or 11. If WebView2 is missing (rare), the installer downloads it.

To uninstall, go to **Settings > Apps > Installed apps > Thamrai > Uninstall**. Your recorded data is kept in the folder above; delete it by hand if you want it gone.

## How time is counted

- Time counts while a program is in front of you. A locked screen, sleep and a display that is off are never counted.
- **Stop counting when I am away** (Settings, off by default) also pauses after 3 minutes without mouse or keyboard input.
- The empty desktop and the taskbar are not counted.
- A **focus session** is at least 25 minutes spent in one program. Breaks of up to 10 minutes in other programs do not end it.
- Days start at midnight in your own time zone. If you often work late, set **A new day starts at** (Settings) to a later hour, up to 11 AM: at 4 AM, for example, time until 4 AM still counts as the evening before. Past days are counted again the same way, and the timeline and hour charts begin at that hour. Weeks start on Sunday.

## Build from source

You need [Node.js](https://nodejs.org) 20 or newer, [Rust](https://rustup.rs) (stable, MSVC) and Visual Studio Build Tools with the "Desktop development with C++" workload.

```
npm install
npm run tauri dev      # run in development
npm run tauri build    # build the installer into src-tauri/target/release/bundle/nsis/
```

## License

Thamrai is licensed under the [Apache License 2.0](LICENSE) (see also [NOTICE](NOTICE)). It includes third-party libraries and fonts under their own licenses, listed with their full texts in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
