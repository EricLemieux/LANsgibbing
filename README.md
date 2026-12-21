# LANsgibbing

A small multiplayer FPS for playing over a LAN. The name mashes up LANsgiving,
a LAN party over Thanksgiving, and gibbing, which is what old-school shooters
call blowing a player into chunks.

One person runs the server, everyone else types its address and a name, and
you're in. There are no accounts and no sign-up. Your name is who you are, and
the server keeps your rating under it.

## What's in it

- Free-for-all, team deathmatch, capture the flag, conquest and turkey hunt.
- Pistol, rifle, shotgun, sniper and rocket launcher, picked up from pads
  around the map, and grenades.
- Cars, tanks and planes. Get in, run people over, shell them, strafe them.
- Explosive barrels and health packs.
- AI bots that fill the lobby until enough people turn up, from target
  practice up to about as good as a person.
- Six maps: shipment, dust2, medina, vale, sanctum and egypt. A map editor in Godot
  to make more.
- A web admin to kick players, change maps and settings mid-game, and browse
  the leaderboard, rounds and stats.
- Spectating, with a free camera or any player's view.
- Linux and Windows. Keyboard and mouse or a gamepad.

## Playing

Download a release for your platform and unpack it. On the machine that hosts:

```
./lansgibbing-server
```

Everyone else starts `lansgibbing` (or `lansgibbing.exe`), enters the host's
address, like `192.168.1.20:7777`, and a name. Bots join to make 8 players
while anyone is in, and drop out as people join.

[Playing](docs/playing.md) covers controls, weapons and vehicles.
[Hosting](docs/hosting.md) covers server options and game modes.

## From source

You need Rust (latest stable), Godot 4 and [just](https://github.com/casey/just).

```
just dev        # a server and a client window on this machine, with 3 bots
just test       # Rust tests, then Godot bots against live servers
```

## Docs

- [Playing](docs/playing.md): controls, weapons, pickups, vehicles, spectating
- [Hosting](docs/hosting.md): running a server, its options, game modes
- [Bots](docs/bots.md): skill levels, how they play, the bot ladder
- [Web admin](docs/web-admin.md): live view, new rounds, settings, password
- [Players and ratings](docs/ratings.md): identity, the database, Elo
- [Making maps](docs/maps.md): the editor's Map tab, blueprints, map entities
- [Development](docs/development.md): commands, repo layout, tests, the trailer
- [Releases](docs/releases.md): building and publishing release archives
- [Networking](docs/networking.md): lag compensation, rate limits, snapshots
- [Performance](docs/performance.md): profiling notes and a fix checklist
- [Protocol](protocol/PROTOCOL.md): wire format and the simulation rules both
  sides follow
