# Drift Overlay

A desktop companion for Hypixel BedWars. Follow your session, see party members in the roster and compare individual player stats. Drift reads the Minecraft log you select and leaves game files alone.

![Drift browser demo showing a fictional match and sortable BedWars roster](docs/preview.png)

Screenshot from the offline browser demo. The player names and match statistics are fictional.

## Try a sample match

With Node.js 22 or newer, run these commands from the repository root.

```sh
cd apps/desktop
npm ci
npm run dev
```

Open [the browser demo](http://localhost:1420) and click a column heading to sort the fictional roster. The demo runs without Minecraft or a key.

## Run the desktop app

Install stable Rust and the [Tauri prerequisites for your OS](https://v2.tauri.app/start/prerequisites/). Stop the demo, then run `npm run tauri dev` from `apps/desktop`. Select your launcher and game log. Run `/who` or `/p list` in game to populate the roster. Toggle the overlay with **Ctrl + Shift + O** or **Cmd + Shift + O**.

### Manual player searches

Local rosters and session totals work offline. The **Players** tab requires a developer key for individual profile searches. Developers working on their own build can provide their own `HYPIXEL_API_KEY` to the Rust process at runtime through a local secret manager. Restart the app after configuring it. Keep keys out of browser code, Git, shared builds and issue reports.

A search resolves the selected name through Minecraft Services and sends its UUID to Hypixel. The app caches stats locally for six hours. Roster events never start lookups. Player notes stay on the device.

Review [Hypixel’s API policy](https://developer.hypixel.net/policies/) and [allowed modifications](https://support.hypixel.net/hc/en-us/articles/6472550754962-Hypixel-Allowed-Modifications) before use. Drift is independent of Hypixel, Mojang and Microsoft.

## Project layout

- [Rust core](crates/core) handles logs, calculations and caching.
- [Desktop](apps/desktop) combines React, TypeScript and a Tauri backend.
- [Website](web) is a static overview of the project.

## Contributing

See the [contribution guide](CONTRIBUTING.md) for a small first change and the checks to run.

Created by [Tron3398-AI](https://github.com/Tron3398-AI) · [MIT license](LICENSE)
