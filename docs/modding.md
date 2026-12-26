# Making a mod

A mod is a folder with files that go on top of the original ones. If you've made mods for the original game, you already know how this works. The same scripts and folders are meant to work here.

## A first mod

Make the folder `user/Fast/scripts/autoexec/` and put this in `fast.cs`:

```
package FastDiscs
{
   function loadMission(%name, %type, %first)
   {
      if (%first)
         exec("scripts/fastdiscs.cs");
      Parent::loadMission(%name, %type, %first);
   }
};
activatePackage(FastDiscs);
```

And this in `user/Fast/scripts/fastdiscs.cs`:

```
datablock LinearProjectileData(DiscProjectile)
{
   dryVelocity = 180;
};
```

Then start it:

```sh
target/release/tribes -mission Katabatic CTF -mod Fast
```

Discs now fly twice as fast. Everything else about them stays as it was, because a second definition of a datablock only changes the fields it names.

Why two files? Scripts in `autoexec` run early, before the stock datablocks exist. A change made there would be overwritten a moment later. So the first file waits until the first mission loads, and then loads the second.

## Which file wins

The engine sees one tree of files. When two have the same path, the later of these wins:

1. the base game
2. the mod's archives (`.vl2`, which are ZIP files), in order of their names
3. the mod's loose files

So a mod can replace `scripts/CTFGame.cs` as a whole by bringing its own. It's usually better to replace single functions, since your mod then also works with other mods. Upper and lower case make no difference in paths. Whatever scripts write goes to your `user/` folder, never to the game's files.

## Changing a function

A function that is defined twice is replaced. To add to it instead, use a package and call the old one through `Parent::`, as `loadMission` does above.

## What you can add

| You want | Look at |
|---|---|
| Other numbers for something that exists | [tweak](../tests/mods/tweak) |
| Something that happens after some time | [timer](../tests/mods/timer) |
| A new weapon with its ammunition | [railgun](../tests/mods/railgun) |
| A weapon with several shots at once | [shotgun](../tests/mods/shotgun) |
| A game mode | [newmode](../tests/mods/newmode) |
| A vehicle | [vehicle](../tests/mods/vehicle) |
| Something on the HUD | [hud](../tests/mods/hud) |

Copy one of these folders to `user/` and change it. Automatic tests play all of them, so they are known to work.

- **Weapons** are three datablocks: the item that lies around, the image in the hand and the projectile. The image's states decide when it fires. Its `onFire` in the scripts creates the shot.
- **Game modes** are found by their file name. `scripts/ArenaGame.cs` adds the type `Arena`. Functions that it doesn't have come from `DefaultGame`.
- **Models and sounds** go in `shapes/` and `audio/`, in the original formats `.dts`, `.dsq` and `.wav`. Buildings are `.dif` files in `interiors/`.

## When something is wrong

Messages of the scripts appear in the terminal, with file and line for a syntax error. One syntax error rejects the whole file, as in the original.

Some functions of the original engine don't exist here yet. A call to one does nothing and gives back empty text. This lists the ones your mod has run into:

```sh
target/release/tribes server -mission Katabatic CTF -mod Fast
```

It only sees calls that happened during those few seconds, so a function that runs when a flag is captured won't show up. A name marked "not in the original either" is probably a spelling mistake, or belongs to a patched version such as TribesNext.

## Limits

- Mods that change the original program itself, by patching its memory or loading a DLL, can't work.
- Scripts can only write inside the `user/` folder. They have no access to a shell or the network.
- Multiplayer only works between programs on one Mac so far. Scripts of a mod get the same calls on both sides as in the original, and a server sends its own datablocks.
- A loop that runs for more than 50 million statements is stopped.
