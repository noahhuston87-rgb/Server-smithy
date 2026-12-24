<p align="center"><img src="assets/anvil.png" width="110" alt="Server Smithy anvil logo"></p>

<h1 align="center">Server Smithy</h1>
<p align="center">Run a server for any of 200 games on your own Windows PC.<br>A native Windows app written in Rust.</p>

---

> [!WARNING]
> **Server Smithy is in its testing phase.**
> Things may break or change between versions. **Keep backups of your servers** (*Backups* in the sidebar makes them
> for you), and don't rely on it yet where losing progress would be a big deal. Please report anything that goes wrong.

> [!IMPORTANT]
> **Friends outside your home need open ports.**
> Server Smithy can open them on routers that allow it (UPnP), if you switch that on. On other routers port forwarding still
> has to be done by you. Until then, only people on your own network can join. See [Letting friends join](#letting-friends-join-port-forwarding).

---

## Games

Minecraft: Java Edition, Counter-Strike 2, DayZ (Stable), Rust, Palworld, ARK: Survival Ascended, ARK: Survival Evolved, Valheim, Terraria, Garry's Mod, Project Zomboid, Seven Days To Die, Enshrouded, FiveM - Grand Theft Auto V Server, Hytale, Left 4 Dead 2, Team Fortress 2, Satisfactory, Factorio, SCUM, Arma 3, Space Engineers, V Rising, Squad and many more. **[See all 200](docs/GAMES.md)**, 114 of them with mod support.

Pick a game, give the server a name, and press **Create and install**. Server Smithy downloads the server from Steam or its
official site, sets it up, picks free ports and starts it.

- **Steam sign-in.** Most servers download without an account. 27 only go to accounts that own the game. For those, a window from
  Valve (SteamCMD) asks for your password and Steam Guard code. Server Smithy never sees them.
- **Game updates.** *Update / repair* fetches new versions and missing files, and keeps your saves and settings.
- **Tested so far.** An automatic test installed and started 147 of the 200 on a clean Windows PC; the list says which. The rest need an owned
  Steam account, a key from you, or haven't been seen running yet. Games change how their servers ship. If one doesn't install or start, please open an issue
  with what the Console says.

## What it does

| | |
|---|---|
| **Console** | Live log with search and filters, command line with history, quick-action buttons. Minecraft also gets a command list and suggestions while you type, modded items included. |
| **Game Settings** | The game's own options as switches, numbers and lists, with search. |
| **Mods** | Search and add mods inside the app (Modrinth, Thunderstore, uMod, ficsit.app, the Vintage Story mod database, ContentDB and the Steam Workshop), update them together, and undo a change that broke something. Or drop files in, switch them on and off, set the load order. |
| **Config Files** | Every settings file of the server, as a form or as text, with search across all of them. |
| **Restarts** | Start again after a crash, scheduled restarts with warnings to players. |
| **Backups** | By hand or automatic, always one before game updates and mod changes, restore, "keep forever", automatic clean-up. Save them on another drive if you like (Settings → Backup folder). |
| **Diagnostics** | Health checks for every server, plus *Ask Claude* to help read a crash. |
| **Join** | The addresses to give friends, a "Can friends join?" check, ports opened on your router, a Windows Firewall button, and an overlay for your game. |
| **Minecraft extras** | Java downloads, mod loaders, Modrinth and CurseForge modpacks, game rules, player and character editor, sleep mode, launchers. |
| **Web remote** | An optional, password-protected page for your phone. Off until you turn it on. |

### Minecraft self-check and self-repair

Every time a Minecraft server starts, Server Smithy checks it first and fixes common problems on its own:

- **All files needed to start are there.** If the server jar is missing, or Forge / NeoForge is missing any of its library files, the mod loader is reinstalled (it reads the pack's `variables.txt` / `manifest.json` to get the right version), and the server starts by itself when that's done.
- **The right Java is installed.** If the version Minecraft needs isn't on the PC, it's downloaded and the server starts afterwards.
- **Client-only mods are taken out of server packs.** Shaders, menus, loading screens, HUD and sound mods crash servers. Each mod's own info file is read (`environment: client`, `clientSideOnly`, client-side-only dependencies), along with a list of well-known client-only mods. Any that match are moved to a `client-only` folder.
- **Broken mod files** (empty or half-downloaded) are moved to `broken-mods`, and **duplicate copies** of the same mod (the older one) to `duplicate-mods`.
- **If it still crashes while starting**, the crash report is read. If a mod tried to load client-only game code, that mod is moved to `client-only` and the server is started again by itself. Damaged jars named in the crash are moved to `broken-mods`. Missing dependencies, the wrong Java and port conflicts are explained in plain words in the console.

Nothing is ever deleted: every moved file is kept next to the `mods` folder with a note explaining why.
**If you move a mod back into `mods` yourself, Server Smithy leaves it alone from then on.**
You can turn self-repair off for a server by setting `"self_repair": false` in its `smithy-rs.json`.

### Shared ports

Several servers can use the same port. **Only one of them can run at a time.** If you start a second one, Server Smithy says which server has the port.

---

## Install

1. Go to the [**Releases**](../../releases) page and download **`ServerSmithy-Setup.exe`**.
2. Run it. It installs for your user only, so it doesn't need administrator rights.
3. Windows may say *"Windows protected your PC"* because the app isn't signed. Click **More info**, then **Run anyway**.

Prefer no installer? Put `Server-Smithy.exe` from the same page in any folder and double-click it.

Needs 64-bit Windows 10 or 11. Your servers live in `Documents\Server Smithy\servers\` unless you choose another place, and
uninstalling never deletes them.

## Updating

- When a new version comes out, the app says so when it opens.
- **Settings → Update…** downloads and installs it. Running servers are stopped safely first, and your servers and settings are kept.
  The old version stays next to it as `Server Smithy-previous.exe`.

**On version 3.1?** Use *Settings → Update the app… → Update from GitHub* there. Your servers carry over as they are.
**On 3.0 or the old Java app?** Run the installer above, or [`Update Server Smithy.bat`](Update%20Server%20Smithy.bat) in the folder with `Server Smithy.exe`.

---

## Letting friends join (port forwarding)

> [!IMPORTANT]
> **Try this first:** press **Join → Check now** on the server's page. It checks the server, Windows Firewall and your router and says
> what's in the way. If your router allows it, **Open the ports on my router** does the forwarding while the server runs.
> If it doesn't, set it up yourself, once per port, as below.

Each server uses one or more ports. **Join** on the server's page lists exactly which ones to open.
For friends outside your home to join, that port has to be opened in **two** places:

**1. Windows Firewall.** Press **Join → Allow in Windows Firewall** on the server's page and approve the Windows prompt. Server Smithy adds a rule for that server's ports only.

**2. Your router.** Log into your router (usually `192.168.1.1` or `192.168.0.1` in a browser) and find *Port Forwarding* (sometimes called *Virtual Server*, *NAT* or *Applications*). Add a rule:

| Setting | Value |
|---|---|
| Port (external and internal) | each port listed under **Join**, e.g. `2456` |
| Protocol | the one shown next to the port (or *Both*) |
| Forward to (internal IP) | your PC's local IP. Server Smithy shows it under **Join** |

**Tips**
- Give your PC a fixed local IP in the router (a *DHCP reservation*). Otherwise the rule breaks when its IP changes.
- Friends join with your **public IP** and the port, e.g. `203.0.113.5:25566`. Your public IP can change, so check **Join** if they suddenly can't connect.
- Never forward a remote console (RCON) port. Server Smithy leaves those out of the list.
- Servers that share a port only need that port forwarded once.
- Some internet providers (CGNAT, many mobile/5G home internet plans) block hosting completely. If forwarding is set up and it still doesn't work, ask your provider for a public IP, or use a tunnel service such as playit.gg.

---

## Build it yourself

You need [Rust](https://rustup.rs) with the Visual Studio C++ build tools, and [Inno Setup 6](https://jrsoftware.org/isdl.php) for the installer.

```bat
build.bat              :: makes "Server Smithy.exe"
make-installer.bat     :: also makes ServerSmithy-Setup.exe
```

### Publishing a new version

1. Change `version` in `Cargo.toml` and push to `main`.
2. On GitHub: **Releases → Draft a new release**, type a tag with the version number in it (e.g. `v4.1.0`), and click **Publish release**.
3. GitHub builds the app and attaches it to the release in a few minutes. Everyone's app then offers the update.

### Checking the games

*Actions → Check game servers* installs and starts real servers on a Windows machine at GitHub and reports which ones came up.

## Project layout

```
src/gui/        The window: every screen, drawn natively with egui
src/games.rs    Creating, installing, configuring and starting any game
src/modhub.rs   Finding, installing and updating mods from mod sites
src/router.rs   Opening ports on the router, and the "Can friends join?" check
src/query.rs    Asking running servers who is on
src/gamemods.rs Mods and Workshop for every game but Minecraft
src/data/       The game list and recipes (made by tools/build_catalog.py)
src/doctor.rs   Minecraft self-check and self-repair
src/web.rs      Commands behind the screens, and the optional phone page
installer/      The Inno Setup script
```

| | |
|---|---|
| Data folder | `Documents\Server Smithy` |
| App log | `Documents\Server Smithy\smithy.log` |
| Per-server settings | `smithy-rs.json` in each server's folder |
| Options | `--no-window` (start in the tray), `--home <folder>`, `--quit` |

## Credits

Most server recipes are converted from [AMPTemplates](https://github.com/CubeCoders/AMPTemplates) by CubeCoders and contributors (MIT licence).
Server Smithy isn't made or endorsed by them, or by any of the games' makers. Everything else is in [THIRD-PARTY.txt](THIRD-PARTY.txt).
