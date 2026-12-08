# Players and ratings

## Identity

Players have no accounts or passwords. A player's name (ignoring ASCII case) is
their identity, and two people can't be in the game under one name at once.
That suits a LAN, where nobody needs to prove who they are.

## The database

The server keeps a SQLite database (`--db`, default `data/lansgibbing.db`;
`--no-db` turns it off). A worker thread owns the connection, so the game loop
never waits on it. The database holds:

- `players`: each name ever seen, with first and last seen times and their
  colour.
- `ratings`: per player and mode, the rating plus rounds, wins, kills, deaths,
  shots, hits and headshots.
- `matches` and `match_players`: one row per finished round, and one per
  player present at its end, with their team, score, shots, hits, headshots
  and rating before and after.

Shots, hits and headshots count hitscan weapons only (pistol, rifle, sniper,
shotgun and vehicle guns). Each shotgun pellet counts as a shot of its own.
A rocket or grenade isn't a shot, even when it kills.

A round's results and rating changes are written in one transaction, so a
crash loses at most the round in progress. Players who leave before a round
ends aren't recorded for it, and neither are bots.

The schema version lives in SQLite's `user_version`. Migrations in
`server/src/persist.rs` run at startup, and the server refuses a database
newer than itself.

## Elo

Ratings are Elo (`server/src/rating.rs`), kept separately for each mode.
Everyone starts at 1000, and K is 32.

In free-for-all, each pair of players present at the end of a round counts as
one game, which the higher score wins (equal scores draw). Each player's
change is K times their average result against expectation.

In team deathmatch, the round is one game between the teams, each at its
players' average rating. The team with the higher score wins, and a tie
draws.
