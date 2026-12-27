# Atlas Dashboard

A native Windows dashboard for two Atlas accounts, written in Rust with egui.
It shows live stats from gumtune.net and only ever reads them.

Choose **Add account** and follow the steps, once for each gumtune login (up to two).
A login works like a password. Logins are encrypted by Windows in `%APPDATA%\Atlas Dashboard\data\logins.dat`
and can only be read by the same Windows user on the same PC. **Settings > Remove** deletes one.

**Live** asks gumtune every 5 seconds whether Atlas has sent anything new, and only loads stats when it has.
An account turns orange after 5 minutes of silence and offline after 15, the same as on gumtune.

**Install** copies the app to `%LOCALAPPDATA%\Programs\Atlas Dashboard` and adds it to Windows search and **Settings > Apps**.
To update, press **Settings > Update** in the newer copy, then close and reopen the app.
Uninstalling there also deletes the saved logins, settings and graph history.

The **Honey and backpack** graphs share one time line: point at either one to read both at that moment. Shaded parts are when the macro was converting.

gumtune only provides the last hour of honey, so longer graphs fill up while the app is open.

Run `Atlas Dashboard.exe`, or build it yourself:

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
| `src/vault.rs` | Reads pasted logins, encrypts them on disk |
| `src/model.rs` | Account data and honey rates |
| `src/sample.rs` | Made-up data for looking around |

`Cargo.lock` holds some crates at older versions because newer ones need extra Windows build tools. Avoid `cargo update`.

Tests: `cargo test`. Add `-- --ignored` to also check that gumtune answers.

To save a picture of every page: `cargo run --release --features shots -- --shots SOME_FOLDER`
