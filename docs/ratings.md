# Players and ratings

## Identity

Players have no accounts or passwords. The client makes a random UUID on its
first run and keeps it in its settings (`player/id` in `user://settings.cfg`).
That ID is who the player is: their rating, history and colour follow it, so
they can change their name whenever they like. Copy the settings file to
another machine to take the ID along. Nobody checks it, which suits a LAN,
where nobody needs to prove who they are.

Two people can't be in the game under one name (ignoring ASCII case) at once,
and one ID can't join twice. Windows that share a settings file, like
`just dev`'s, need `--id UUID` on the command line to play side by side.

Databases from before IDs keep their players. The first time someone joins
under one of those names, ignoring case, they take over that player's history.

## The database

The server keeps a SQLite database (`--db`, default `data/lansgibbing.db`;
`--no-db` turns it off). A worker thread owns the connection, so the game loop
never waits on it. The database holds:

- `players`: each ID ever seen, with its latest name, first and last seen
  times and colour. Names can repeat. The bot ladder's bots and players from
  before IDs have no ID, and their names stay unique.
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
