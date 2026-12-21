# Web admin

The server runs a small web admin (axum, with htmx bundled into the binary) at
`--admin`, default `http://127.0.0.1:7780/`. `--no-admin` turns it off.

## Pages

**Live** refreshes every second. It shows the map, the next map and mode, round phase, time left and
every connected player with score, rating, ping and address (or, for a bot,
its skill). Its buttons kick a player (their client shows "an admin kicked
you") or end the round now, scored as if the time limit had run out, so it
counts for ratings. There are no bans: the game is meant for people who trust
each other.

**New round** starts a round at once on a map from `--maps` (default `maps/`),
in either mode, with the checked weapons and a spawn weapon. The form opens on
what's in play, so changing only the map keeps the rest, and leaving
everything restarts the round. A round in progress ends without being scored;
press End round first if it should count. The map list is read when the page
loads, so a new `.map` file shows up on reload.

**Settings** changes the lobby size, bot skill range, score limit, time limit
and intermission while the server runs.

**Leaderboard**, **Rounds**, **Stats** and the round and player pages read the
database. Stats has totals, rounds by day, maps, leaders and single-round
records; a player's page adds their own history. These pages open their own
read-only connections and never touch the game loop.

## Password

The admin asks for a password (HTTP Basic auth, any user name) taken from the
`LANSGIBBING_ADMIN_PASSWORD` environment variable. Unset, the server makes one
up at startup and prints it. Set to an empty string, there's no login. The
justfile sets it empty, so `just server` and `just dev` have none.

The admin listens on loopback by default. Binding it to a LAN address with no
password lets anyone on that network kick players, and the server prints a
warning when you do. Its POSTs require the `HX-Request` header, so a page on
another site can't send them through your browser.

## How it talks to the game

The game loop stays synchronous. It publishes a status snapshot to the admin
three times a second and applies admin commands at the start of a tick. The
POST waits for that, so the page you see afterwards already shows the kick.
