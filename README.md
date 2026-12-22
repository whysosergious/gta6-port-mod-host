# GTA6 port mod host

Loads mods into the GTA6 PC port (vodka, larp and their forks) without changing the port itself. You put one DLL next to the port's executable (`vodka.exe` or `larp.exe`) and your mods in a folder beside it. No custom build, no launcher settings.

## Install

1. Download the zip from [Releases](https://github.com/whysosergious/gta6-port-mod-host/releases) and copy `xinput1_4.dll` next to the port's executable (`vodka.exe` or `larp.exe`).
2. Make a folder named `middleware` there and put your mods in it:
   ```
   <port folder>\
     vodka.exe  (or larp.exe)
     xinput1_4.dll
     middleware\
       some_mod.dll
   ```
3. Start the game the way you always do.

`middleware\host.log` says which mods were loaded. It is written fresh at every start.

To uninstall, delete `xinput1_4.dll`. To drop one mod, delete its DLL.

**If there is already an `xinput1_4.dll` in that folder**, it belongs to another mod. Don't overwrite it. Rename it to `xinput1_4_next.dll` and then copy this one in. The host passes the controller calls on to it, so both keep working.

> **Status:** new. Loading mods, hooks, hotkeys and menus have been tried in the game, on one PC and one custom build of vodka. Going by their source, current vodka, larp, Amer and Bandaid start the game the same way and should work, but they have not been tried. LarpMoreBetter 0.7.0 loads its controller library differently, so the host probably does nothing there. If it does nothing for you, open an issue with your build and `middleware\host.log`.

Game version 1.0.2.1 only. On any other version the host loads no mods and says so in `host.log`.

## Is it safe?

A mod is a DLL that runs with the same rights as the game, so only use mods you trust. The source of this one is all here and you can build it yourself.

An antivirus may not like a DLL with a Windows name that isn't from Microsoft. Any mod loader that works this way has that problem.

## What works

| | |
|---|---|
| Hooks and patches in the game's code | yes |
| A call every frame | yes, with the frame time. The draw count is always 0. |
| Hotkeys | yes, but a key can't be hidden from the game, so the game sees it too |
| Menu panel | yes, in windowed and borderless mode |
| vodka's F10 settings (`setting`) | no, answers "unknown" |
| Lookups (`query`) | `frame.last_us`, `frame.last_draws`, `image.base` |

## How it works

The port uses `xinput1_4.dll` for controllers. ("vodka" below means whichever port you use.) Windows looks for it next to the exe before it looks in its own folder, so it finds the host first. The host passes every controller call on to the real library.

Then it has to pick the right moment. vodka loads the game into its own process, puts its own hooks in, and starts the game on a thread it calls `title-main`. The host watches for that name. At that point all of vodka's changes are in place and the game hasn't run a single instruction, so it's a good time to load mods.

If vodka has already hooked a function a mod wants, the mod's hook goes in front and calls vodka's after it.

The menu panel is a small window of its own on top of the game that the mouse goes straight through. It doesn't touch how the game or vodka draws.

If a vodka build has this mod interface built in and turned on (`LARP_MIDDLEWARE=1`), the host does nothing, so mods aren't loaded twice.

## Writing a mod

A mod is a DLL with one export:

```rust
#[unsafe(no_mangle)]
pub extern "C" fn larp_middleware_init(api: *const Api) -> i32 { /* 0 = loaded */ }
```

It runs before the game starts. Hooks, patches and callbacks can only be set up in there. The interface is plain C, described in [`api/src/lib.rs`](api/src/lib.rs), and [`example`](example/src/lib.rs) is a working mod in under 100 lines.

`patch` and `call_site` compare the code with what you expected before they change it. If it's something else you get an error back and the game is left as it was. `hook` doesn't compare anything, so check the function yourself if you aren't sure of the address.

## Build

```
cargo build --release --workspace
```

You get `target\release\xinput1_4.dll` and `target\release\example_mod.dll`. Tests run with `cargo test`.

## License

GPL-3.0-or-later. Hooks are placed with [MinHook](https://github.com/TsudaKageyu/minhook) by Tsuda Kageyu, included in `minhook\` under its own BSD license.

Not affiliated with Rockstar Games or Take-Two. There are no game files in here.
