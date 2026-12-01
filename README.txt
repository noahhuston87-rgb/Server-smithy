SERVER SMITHY 3.1 — Rust edition
================================

!! TESTING PHASE: things may change or break. Keep backups of your worlds.
!! PORT FORWARDING IS NOT AUTOMATIC: friends outside your home can't join until
!! you open each server's port in Windows Firewall and your router. Steps:
!! https://github.com/noahhuston87-rgb/Server-smithy#letting-friends-join-port-forwarding

A rewrite of Server Smithy in Rust: one small .exe with no add-ons or Java UI.
It opens in its own app window (using Edge or Chrome in app mode),
and the same screens work as the web panel on your phone.

MAKE THE INSTALLER (once)
  1. Unzip this folder anywhere.
  2. Double-click make-installer.bat. It builds Server Smithy (installing
     Rust first if needed) and creates ServerSmithy-Setup.exe here.
  3. Upload that one file anywhere: Google Drive, Discord, a USB stick.
     On any Windows PC, download it and double-click to install.
     Windows may say "Windows protected your PC" (the installer isn't signed):
     click "More info" then "Run anyway".
  The installer puts Server Smithy in your user folder (no admin needed),
  adds Desktop and Start menu shortcuts, and lists it in Settings > Apps for
  uninstalling. Running a newer installer updates it; running servers are
  stopped safely first. Uninstalling never deletes your servers or worlds.

UPDATING
  Settings -> Update the app... -> "Update from GitHub" downloads and installs
  the newest version for you (servers are stopped safely first). The app also
  tells you when an update is out. Releases:
  https://github.com/noahhuston87-rgb/Server-smithy/releases

BUILD WITHOUT AN INSTALLER
  1. Unzip this folder anywhere (e.g. Documents\Server Smithy Rust).
  2. Double-click build.bat. If Rust isn't installed it offers to install it
     (official installer, no Visual Studio needed).
  3. When it finishes, double-click "Server Smithy.exe".

YOUR SERVERS
  It uses the same data folder as before: Documents\Server Smithy\servers\.
  Every server folder there shows up automatically (jango server, RLCraft
  Dregora, Homestead, ...). Your worlds and files are not changed.
  Server Smithy keeps its own settings in smithy-rs.json inside each
  server's folder, so check RAM / Java on the Launch tab the first time.
  Run either the old Java app or this one, not both at the same time.

WHAT'S IN IT (same layout as the old Java version)
  Console        Live log with filters/search/follow/copy, command history, the
                 Commands pull-out, quick-action buttons, and DROPDOWNS while you
                 type: /give lists every item (mods included), plus effects,
                 enchantments, mobs, blocks, players and game rules.
  Launch & RAM   Jar / start script / Forge args, Java (auto per version), RAM,
                 port, performance flags, install mod loader, sleep mode
                 (sleeps when empty, wakes when someone joins), low priority.
  Restarts       Crash restarts, scheduled restarts with warnings, offline backup.
  Mods           Turn mods on/off.        Mod Settings: switches & numbers.
  Game Rules     Server settings + game rules, re-apply on start.
  Players        Live actions, character editor, deaths, homes, teleports.
  Settings       server.properties table.  Spawns: spawn switches & rates.
  Sidebar        New server (vanilla/Paper/Fabric/Forge, Modrinth & CurseForge
                 modpacks, server-pack zips, server jars), Diagnostics + Ask
                 Claude, Backups, Java downloads, Web remote, Launchers.
  Play pull-out  Open your launcher, join addresses, add to Multiplayer list,
                 copy join info, overlay over Minecraft.
  Settings menu  Start/stop all, start with Windows, tray, update, about.
  Not carried over: Java add-ons (.jar) - use quick actions with run: steps.

SELF-CHECK
  Before every start: missing server/loader files are reinstalled, the right
  Java is downloaded, and client-only, broken and duplicate mods are moved out
  of the mods folder (into client-only, broken-mods, duplicate-mods - never
  deleted). If a server still crashes while starting because of a client-only
  mod, that mod is moved and the server starts again by itself. Put a mod back
  in mods and it's left alone from then on.
  Servers can share a port; only one of them can run at a time.

CLOSING
  Closing the window while servers are running keeps them running in the
  background. Open Server Smithy again to get the window back. To shut
  everything down: Settings -> "Stop all servers & quit".

FILES
  Data folder:  Documents\Server Smithy
  App log:      Documents\Server Smithy\smithy.log
  Options:      server-smithy.exe --no-window   (run without opening a window)
                server-smithy.exe --home <folder>  (use a different data folder)
