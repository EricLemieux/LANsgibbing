# Bots

Bots make up the numbers when there aren't enough people. The server starts
its own to fill `--lobby` (see [Hosting](hosting.md#bots)), and
`lansgibbing-bot` runs more from any machine:

```
just bots --count 2 192.168.1.20:7777     # 2 more bots, from here
just bots --help
```

Each bot picks a name ending in "(bot)" and a random colour. Nobody else may
use a name that ends that way. Bots have no rating and aren't saved: a round's
record and the rating changes leave them out, so a game against bots doesn't
move anyone's rating.

## Skill

Skill runs from 0 to 10. The server picks each bot's skill at random from
`--bot-skill` (default 3-8) when it joins, and again at the start of every
round, so a game mixes good bots and bad ones. One number, like
`--bot-skill 10`, makes them all the same. Bots from `lansgibbing-bot` play at
whatever skill the server gives them.

| Skill | Plays like this |
|---|---|
| 0 | Stands still: target practice |
| 1 | Walks about and never shoots |
| 2 | Stands and shoots once it notices you, nearly a second later, and mostly misses |
| 3 | Also hears shots, picks up better weapons and swaps between them, throws grenades now and then, goes for a health pack when down to 60 health, and sometimes takes a car or tank |
| 4 to 6 | Strafes, keeps its distance, hunts people it's heard or lost sight of, runs from grenades, and won't blow itself up with a rocket. From 5 it leads rockets and flies planes |
| 7 to 9 | Hops about in fights and swaps off a sniper while it waits to fire again |
| 10 | About as good as a person: reacts in a quarter of a second, and aims for the head |

Aim gets better and faster all the way up, and so does how often a bot goes
for the head. A bot turns toward its target as fast as its skill allows, and
its aim wobbles by an amount it doesn't know about. It fires once it thinks
it's on target, so the wobble decides whether it hits.

## How they play

Bots don't cheat. Each is a client like the game: it connects over ENet, gets
the same messages, and sends one input per tick. It only sees people in front
of it with nothing in the way. It finds its way around with a grid of standing
spots worked out from the map, joined wherever the game's own movement rules
can walk, step, drop or jump from one spot to the next, so it climbs ramps and
stairs and jumps onto boxes.

Anyone in an enemy vehicle is a target, and the better bots step out of a fast
vehicle's path. A bot with a grenade sometimes lobs it at someone on foot 7 to
20 m away, aiming short so it rolls on to them, and walks over a grenade pad
when it has none left. Bots that drive keep to open ground: cars run people over,
tanks stop and fire, and planes cruise between waypoints and dive at targets.

Bots play the objective modes. In capture the flag a third of them guard their
base and the rest go for the other team's flag; a carrier heads home, and
anyone whose flag is out goes to return it or chases the carrier. In conquest
they head for the nearest point their team doesn't hold, every other bot
picking the second nearest so they spread out, and stand on it. In turkey hunt
they chase the turkey and leave everyone else be unless they come within 12 m.

The objective comes first. The turkey, or whoever has the bot's flag, gets shot
before anyone else in sight. Anyone else who turns up gets shot on the move:
the bot keeps walking to the flag, point or turkey instead of stopping to
fight, or holds its ground once it's there. A carrier shoots from the hip so
it doesn't slow down.

The server runs its bots on threads of their own: 7 bots cost about 4% of one
core in a release build.

## The bot ladder

`just bot-ladder` plays rounds of free-for-all between bots only and rates
each skill level by Elo, the same way the server rates people. The rounds run
in memory with no network, eight or so at a time, so 1000 rounds of 4 bots
take under a minute on 8 cores. Each round picks 4 different skills from 0 to
10 and either shipment or dust2, and plays to 20 kills or 10 minutes.

```
just bot-ladder                              # 1000 rounds
just bot-ladder 300 --players 8 --maps vale  # 300 rounds of 8 bots on vale
just bot-ladder 0                            # play nothing, just export again
just bot-ladder 0 --help                     # every option
```

The rounds go into their own database, `data/bot-ladder.db`, with the server's
schema. The bot for skill 7 is the player `skill 7 (bot)`. Ratings carry on
from one run to the next; `--fresh` starts over. After the rounds it prints a
table of ratings, accuracy and headshots, and writes three CSV files to
`dist/bot-ladder/` for graphing:

- `rounds.csv`: a row per player per round, with the map, the round's length,
  score, kills, deaths, shots, hits, headshots and rating before and after.
- `elo.csv`: a row per round, from round 0 before any were played, and a
  column per skill with its rating after that round. A skill that sat a round
  out keeps its rating, so each column is a line on a graph.
- `skills.csv`: each skill's totals, final rating, accuracy and share of hits
  that were headshots.

Skills 0 and 1 never shoot, so they never win and keep sinking for as long as
the ladder runs. Every other level settles between them and skill 10.

The ladder's spacing also balances teams. When the server evens out teams in
team deathmatch, a skill 10 bot counts as a new player (1000) and each level
below as 200 less.
