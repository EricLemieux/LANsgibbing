# lan-fps

A small multiplayer FPS for playing over a LAN. The Godot 4 client talks to an
authoritative Rust server over ENet. `protocol/PROTOCOL.md` is the wire format
and the simulation rules both sides follow.

## Running

```
just server                      # 0.0.0.0:7777, maps/arena.map, data/lan-fps.db
just client 192.168.1.20:7777 ada
just test                        # Rust tests, then Godot bots against live servers
```

`just server --help` lists the server options: map, score and time limits,
intermission length, and the database path.

## Layout

| Path | What's there |
|---|---|
| `protocol/PROTOCOL.md` | Wire format, shared constants, movement, collision and round rules |
| `server/` | Rust server: `sim` (world), `game` + `mode` (rounds), `map`, `server` (ENet + tick loop), `persist` + `rating` (SQLite) |
| `client/` | Godot project: `net/` (connection, codec, map, movement), `game/` (scene, prediction, interpolation), `tests/bot.gd` |
| `client/maps_src/` | Map scenes for the Godot editor; `just export-map NAME` writes `maps/NAME.map` |
| `maps/` | Map files the server loads |
| `spike/` | The original Godot-to-rusty_enet compatibility spike |

## Players and ratings

Players have no accounts or passwords: a player's name (ignoring ASCII case) is
their identity, and two people can't be in the game under one name at once. That
suits a LAN, where nobody needs to prove who they are.

The server keeps a SQLite database (`--db`, default `data/lan-fps.db`; `--no-db`
turns it off). A worker thread owns the connection, so the game loop never waits
on it. The database holds:

- `players`: each name ever seen, with first and last seen times.
- `ratings`: per player and mode, the rating plus rounds, wins, kills and deaths.
- `matches` and `match_players`: one row per finished round, and one per player
  present at its end, with their score and rating before and after.

Ratings use free-for-all Elo (`server/src/rating.rs`). Everyone starts at 1000.
At the end of a round, each pair of players present counts as one game, which
the higher score wins (equal scores draw). Each player's change is K = 32 times
their average result against expectation. A round's results and rating changes
are written in one transaction, so a crash loses at most the round in progress.
Players who leave before a round ends aren't recorded for it.

The schema version lives in SQLite's `user_version`. Migrations in
`server/src/persist.rs` run at startup, and the server refuses a database newer
than itself.

## Toolchain note

`server/` builds with Rust 1.77. Newer rusqlite releases need edition 2024, so
`rusqlite` is pinned to 0.31. Lift the pin after upgrading the toolchain.
