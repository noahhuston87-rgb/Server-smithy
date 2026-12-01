<p align="center"><img src="assets/anvil.png" width="110" alt="Server Smithy anvil logo"></p>

<h1 align="center">Server Smithy</h1>
<p align="center">A Minecraft server manager for Windows, written in Rust. One small .exe, no Java needed to run the app itself.</p>

---

> [!WARNING]
> **Server Smithy is in its testing phase.**
> Things may break, change, or behave unexpectedly between versions. **Keep backups of your worlds**
> (Server Smithy can make them for you: *Backups* in the sidebar), and don't rely on it yet for a server
> where losing progress would be a big deal. Please report anything that goes wrong.

> [!IMPORTANT]
> **Port forwarding still has to be done by you.**
> Server Smithy runs the servers, but it **cannot** open your router or Windows Firewall for you.
> Until you do that, only people on your own Wi-Fi / network can join. Friends outside your home
> will not be able to connect. See [Letting friends join (port forwarding)](#letting-friends-join-port-forwarding) below.

---

## What it does

| | |
|---|---|
| **Console** | Live log with search and filters, command history, a clickable command list, quick-action buttons, and dropdowns while you type (`/give` lists every item, including modded ones). |
| **Launch & RAM** | Server jar / start script / Forge & NeoForge args, Java picked automatically for the Minecraft version, RAM, port, performance flags, *Install mod loader*, sleep mode, low priority. |
| **Self-check & self-repair** | Before every start it checks that everything needed is there and fixes what it can (see below). |
| **Restarts** | Restart after crashes, scheduled restarts with in-game warnings, backups while offline. |
| **Mods / Mod Settings** | Turn mods on and off; mod config files shown as switches, numbers and dropdowns. |
| **Game Rules & Server settings** | Every game rule and every `server.properties` setting (difficulty, PvP, allow-flight, hardcore…). |
| **Players** | Live actions (heal, feed, teleport, give), character editor, deaths, homes, `!tpa` / `!home` / `!back` / `!spawn` for non-ops. |
| **Backups** | Manual, automatic and scheduled backups with restore, "keep forever", and automatic cleanup. |
| **New server** | Vanilla, Paper, Purpur, Fabric, Forge, NeoForge, Modrinth & CurseForge modpacks, server-pack zips, existing folders. |
| **Diagnostics** | Health checks for every server, plus *Ask Claude* to help read crash reports. |
| **Web remote** | Password-protected panel for your phone, with the same screens as the app. |
| **Play** | Join addresses, add to the Multiplayer list, copy join info, overlay over Minecraft. |

### Self-check & self-repair (new in 3.1)

Every time a server starts, Server Smithy checks it first and fixes common problems on its own:

- **All files needed to start are there.** If the server jar is missing, or Forge / NeoForge is missing any of its library files, the mod loader is reinstalled (it reads the pack's `variables.txt` / `manifest.json` to get the right version), and the server starts by itself when that's done.
- **The right Java is installed.** If the version Minecraft needs isn't on the PC, it's downloaded and the server starts afterwards.
- **Client-only mods are taken out of server packs.** Shaders, menus, loading screens, HUD and sound mods crash servers. Each mod's own info file is read (`environment: client`, `clientSideOnly`, client-side-only dependencies), along with a list of well-known client-only mods. Any that match are moved to a `client-only` folder.
- **Broken mod files** (empty or half-downloaded) are moved to `broken-mods`, and **duplicate copies** of the same mod (the older one) to `duplicate-mods`.
- **If it still crashes while starting**, the crash report is read. If a mod tried to load client-only game code, that mod is moved to `client-only` and the server is started again by itself. Damaged jars named in the crash are moved to `broken-mods`. Missing dependencies, the wrong Java and port conflicts are explained in plain words in the console.

Nothing is ever deleted: every moved file is kept next to the `mods` folder with a note explaining why.
**If you move a mod back into `mods` yourself, Server Smithy leaves it alone from then on.**
You can turn self-repair off for a server by setting `"self_repair": false` in its `smithy-rs.json`.

### Shared ports

Several servers can use the same port (for example, everything on 25565). **Only one of them can run at a time.**
If you try to start a second one, Server Smithy tells you which server has the port and asks you to stop it first. A server that is only *sleeping* on that port gives it up automatically.

---

## Install

1. Go to the [**Releases**](../../releases) page.
2. Download **`Server-Smithy.exe`** and put it in any folder (for example `D:\ServerSmithy`), then double-click it.
   Want a proper installer with Start-menu shortcuts and an uninstaller instead? Download the source and run
   `make-installer.bat` on your PC; it makes `ServerSmithy-Setup.exe`.
3. Windows may say *"Windows protected your PC"* because the app isn't signed. Click **More info**, then **Run anyway**.

Your servers live in `Documents\Server Smithy\servers\`. Every server folder there shows up automatically.
Uninstalling never deletes your servers or worlds.

## Updating (no re-downloading)

New versions are published here on GitHub, and Server Smithy updates itself from them:

- When a new version comes out, the app shows a notice when it opens.
- **Settings → Update the app… → Update from GitHub** downloads and installs it.
  Running servers are stopped safely first. The app restarts on the new version, and your servers and settings are kept.
  The old version is kept as `Server Smithy-previous.exe` in case you need to go back.

**Coming from 3.0 or the old Java app?** Those versions don't have the GitHub button yet. Do this once:
double-click [`Update Server Smithy.bat`](Update%20Server%20Smithy.bat) in the folder where `Server Smithy.exe` is.
It downloads the newest release and swaps it in. After that, updates come through the button.

---

## Letting friends join (port forwarding)

> [!IMPORTANT]
> This part is **not automated**. You have to set it up yourself, once per port.

Each server uses a port (25565 by default; Server Smithy shows it on the *Launch & RAM* tab).
For friends outside your home to join, that port has to be opened in **two** places:

**1. Windows Firewall.** Open *Command Prompt as administrator* and run this once for each port (change the number):

```bat
netsh advfirewall firewall add rule name="Minecraft 25565 TCP" dir=in action=allow protocol=TCP localport=25565
netsh advfirewall firewall add rule name="Minecraft 25565 UDP" dir=in action=allow protocol=UDP localport=25565
```

**2. Your router.** Log into your router (usually `192.168.1.1` or `192.168.0.1` in a browser) and find *Port Forwarding* (sometimes called *Virtual Server*, *NAT* or *Applications*). Add a rule:

| Setting | Value |
|---|---|
| Port (external and internal) | the server's port, e.g. `25565` |
| Protocol | TCP and UDP (or *Both*) |
| Forward to (internal IP) | your PC's local IP. Server Smithy shows it under **Play → Join addresses** |

**Tips**
- Give your PC a fixed local IP in the router (a *DHCP reservation*). Otherwise the rule breaks when its IP changes.
- Friends join with your **public IP** and the port, e.g. `203.0.113.5:25566`. Your public IP can change, so check **Play → Join addresses** if they suddenly can't connect.
- Servers that share a port only need that port forwarded once.
- Some internet providers (CGNAT, many mobile/5G home internet plans) block hosting completely. If forwarding is set up and it still doesn't work, ask your provider for a public IP, or use a tunnel service such as playit.gg.

---

## Build it yourself

Server Smithy is plain Rust with **no external crates**, so it builds offline.

```bat
build.bat              :: installs Rust if needed, then builds "Server Smithy.exe"
make-installer.bat     :: same, plus ServerSmithy-Setup.exe (uses Windows' built-in IExpress)
```

or by hand: `cargo build --release`

### Publishing a new version

1. Bump `version` in `Cargo.toml` and push to `main`.
2. On GitHub: **Releases → Draft a new release**, type a tag with the version number in it (e.g. `v3.2.0` or `Server_Smithy_3.2`),
   write what changed, and click **Publish release**.
3. GitHub Actions builds `Server-Smithy.exe` and attaches it to that release
   (takes a few minutes). Everyone's app then sees the update and can install it with one click.

## Project layout

```
src/            Rust source (main.rs, server.rs, web.rs, doctor.rs = self-check/self-repair, ...)
src/ui/         The app's screens (HTML/CSS/JS built into the .exe) and fonts
assets/         Icon and Windows resources
installer/      Installer scripts
extras/         Example quick-actions file and the "Build Server Smithy 3.bat" side-by-side install script
```

## Files on your PC

| | |
|---|---|
| Data folder | `Documents\Server Smithy` |
| App log | `Documents\Server Smithy\smithy.log` |
| Per-server settings | `smithy-rs.json` in each server's folder |
| Options | `Server Smithy.exe --no-window`, `--home <folder>`, `--quit` |

Fonts: Chakra Petch and Michroma, under the SIL Open Font License (see `src/ui/fonts`).
