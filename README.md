# Atlas Dashboard

A native Windows dashboard for two Atlas accounts, written in Rust with egui.
It shows live stats from gumtune.net and only ever reads them.

## Install

1. Download [Atlas-Dashboard-Setup.exe](https://github.com/LameXDo/atlas-dashboard/releases/latest/download/Atlas-Dashboard-Setup.exe) and open it.
2. If Windows says it protected your PC, choose **More info > Run anyway**. It says that because the app isn't signed.
3. Press **Install**. After that, search Windows for **Atlas Dashboard**.

Run the setup again to update. It always gets the newest release.

## Use

Choose **Add account** and follow the steps, once for each gumtune login (up to two).
A login works like a password. Logins are encrypted by Windows in `%APPDATA%\Atlas Dashboard\data\logins.dat`
and can only be read by the same Windows user on the same PC. **Settings > Remove** deletes one.

**Live** asks gumtune every 5 seconds whether Atlas has sent anything new, and only loads stats when it has.
An account turns orange after 5 minutes of silence and offline after 15, the same as on gumtune.

Installing copies the app to `%LOCALAPPDATA%\Programs\Atlas Dashboard` and adds it to Windows search and **Settings > Apps**.
Uninstalling there also deletes the saved logins, settings and graph history.

The **Honey and backpack** graphs share one time line: point at either one to read both at that moment. Shaded parts are when the macro was converting.

gumtune only provides the last hour of honey, so longer graphs fill up while the app is open.

## Build it yourself

    cargo build --release

Keep the project in a short path such as `C:\dev\atlas`. Rust builds fail on Windows when paths get too long.

| File | What it does |
|---|---|
| `src/app.rs` | App state, sidebar, refresh timer, alerts, rename window |
| `src/pages.rs` | Home, account, compare, activity and settings pages |
| `src/widgets.rs` | Buttons, cards, progress bars, rings |
| `src/curve.rs` | Graph maths and drawing: smoothing, curves, anti-aliased lines |
| `src/chart.rs` | Axes, animation, crosshair and tooltip |
| `build.rs` | Puts the icon into the `.exe` |
| `src/theme.rs` | Every colour and font |
| `src/live.rs` | Loads stats from gumtune in the background, keeps graph history |
| `src/details.rs`, `src/extras.rs` | Quests, inventory, amulets, shop, blender, Guiding Star: reading and drawing them |
| `src/hour.rs` | Backpack graph, last hour summary and pie chart |
| `src/icons.rs` | Downloads game pictures from gumtune once and keeps them |
| `src/install.rs` | Windows search, Settings > Apps, uninstalling |
| `src/setup.rs` | The setup program: downloads the newest release and installs it |
| `src/vault.rs` | Reads pasted logins, encrypts them on disk |
| `src/model.rs` | Account data and honey rates |
| `src/sample.rs` | Made-up data for looking around |

`Cargo.lock` holds some crates at older versions because newer ones need extra Windows build tools. Avoid `cargo update`.

Tests: `cargo test`. Add `-- --ignored` to also check that gumtune answers.

To save a picture of every page: `cargo run --release --features shots -- --shots SOME_FOLDER`

For a release, build with `RUSTFLAGS="--remap-path-prefix=$HOME=home"` so your Windows username doesn't end up in the files.
Attach them as `Atlas-Dashboard.exe` and `Atlas-Dashboard-Setup.exe`, because the setup looks for the first name.
