# Playing

## Joining

Start the client, enter the server's address (`192.168.1.20:7777`), a name and
a colour, and connect. Spectate joins without a player, to watch. The client
remembers all three, and an ID it makes on the first run. The server knows you
by that ID, so you can change your name and keep your rating and history. Do it
on the connect screen, or mid-game in the Escape menu's Game tab. The server
also saves your colour, so it comes back if you stop picking one. See
[ratings](ratings.md#identity).

Nobody else can be in the game under your name (ignoring ASCII case) while
you are. Names ending in `(bot)` are for bots.

## Controls

| Action | Keyboard and mouse | Gamepad |
|---|---|---|
| Move | WASD | Left stick |
| Look | Mouse | Right stick |
| Jump | Space | A |
| Fire | Left click | Right trigger |
| Zoom (aim down the sights) | Hold right click | Left trigger |
| Sprint | Hold Shift | Click left stick, until you stop going forward |
| Crouch | Hold Ctrl | Click right stick to crouch or stand |
| Pick up, get in or out | E | X |
| Swap weapons | Q or mouse wheel | Y |
| Reload | R | B |
| Throw a grenade | G | LB |
| First or third person | V | D-pad up |
| Scores | Tab | Back |
| Menu | Escape | Start |

Zooming slows you down, stops a sprint and tightens your aim. Shots from the
hip stray a little. Crouching in the air pulls your feet up, which gets you
onto ledges a plain jump can't. You can't stand up under something low.

Everyone hears your footsteps from where you are. Sprinting is loud, and
crouched you hardly make a sound. Shots far off reach you as a dull boom, and a
near miss snaps past your ear. There's no hit marker or kill sound; you
hear your bullets land.

Third person puts the camera behind your right shoulder, looking at whatever
your aim is on, so the crosshair still shows where your shots land. Zooming
looks through your own eyes until you let go. The Escape menu's
Graphics tab has the same switch.

The Escape menu rebinds every action and holds the rest of the settings,
sound volume among them.

## Weapons

| Weapon | Body | Head | Fires | Clip | Spare | Reload |
|---|---|---|---|---|---|---|
| pistol | 50 | 100 | once per click, at most 3.75 times a second | 12 | 48 | 1.5 s |
| rifle | 20 | 40 | 9 times a second while held | 30 | 120 | 2 s |
| sniper | 100 | 200 | once per click, then waits 2 s | 5 | 20 | 3 s |
| rocket | 500 | 500 | once a second while held | 1 | 4 | 1.5 s |
| grenade | 200 | 200 | thrown, once per press | | up to 3 | |
| shotgun | 15 a pellet | 30 a pellet | 9 pellets per click, at most twice a second | 6 | 24 | 2 s |

Players are a box body with a ball head, and those are the hitboxes. The eyes
only show which way someone faces; shots pass through them.

You hold two weapons. In free-for-all you spawn with a random one and a
pistol, in team deathmatch with a rifle and a pistol, unless the host picked
something else. Weapons lie on pads around the map and come back 10 s after
someone takes one. Walk up to one and press E. It fills your empty slot, or
replaces the weapon in your hand, which is lost. You can't pick up a weapon
you already have. Each weapon keeps its own wait, so swapping away from the
sniper and back doesn't make it fire any sooner.

The shotgun fires 9 pellets in a fixed pattern: one where you aim, four in a
ring around it and four more halfway out. Aimed at the chest, all of them
land within about 5 m and 7 still land out to about 13 m, and 7 kill. By
15 m only one or two hit, and it reaches no further than 40 m. Zooming tightens where the pattern goes but not the
pattern itself.

Every shot takes a round from the clip. When the last one goes, the weapon
reloads from its spare rounds by itself; press R to top up a clip before
then. You can't fire while reloading, and swapping weapons stops the reload,
so it starts over when you swap back. The HUD shows each weapon's clip and
spare rounds. A weapon you pick up comes full. To get more spare rounds,
walk over a pad holding a weapon you already have: it fills your spare
rounds for that weapon, and the pad empties like any other pickup. A pad
stays put if your spare rounds for its weapon are already full.

Rockets fly at 25 m/s and blow up on whatever they hit. A direct hit does 500,
enough to destroy a car and everyone in it. The blast hurts everyone within
3.5 m, you included, from 500 at its heart down to nothing at the edge, unless
a wall is in the way. That kills anyone within 2.8 m, so a near miss is
enough. People inside a car are safe from the blast itself; the car takes the
damage.

Grenades don't take a slot. You spawn with one and throw it with G, whatever
you're holding (but not while sprinting). It flies where you look, bounces off
walls and the floor, rolls a little, and blows up 2.5 s after it leaves your
hand. The blast hurts everyone within 5 m, you included, from 200 at its heart
down to nothing at the edge, so it kills anyone within 2.5 m unless a wall is
in the way. A level throw from standing lands about 6 m out and rolls on to
about 10 m; aim higher to go further. Walk over a pad holding a grenade to
carry 3. The pad stays put if you already have 3. The HUD shows how many you
have under your weapons.

## Health packs

A red plus is a health pack. Walk into one while you're hurt and you're back
to 100 health, with a green flash. At full health you walk straight through
and leave it for someone else. A pack comes back 20 s after it's taken.

## Barrels

A red cylinder, a metre tall, is an explosive barrel. Shoot it for 50 damage
(one pistol shot, three from the rifle) and it blows up like a rocket: anyone
within about 2.8 m dies, and its blast sets off other barrels nearby, a tick
later each, so a row of them goes off in turn. The kills are yours, or a
suicide if you were too close. You and vehicles walk through barrels, but
shots and rockets stop at them. A barrel comes back 30 s after it blows up.

Every weapon, pack and barrel is back at the start of a round.

## Objectives

Capture the flag, conquest and turkey hunt (see
[Hosting](hosting.md#game-modes) for their rules) put their objectives on the
map: flags standing on coloured pads at each team's base, big circles on the
ground for conquest's points, or an orange arrow over the turkey's head. A
small arrow over each flag, each point's letter and the turkey's arrow show
through walls. Under the round clock, a smaller line in the teams' colours says
where each flag is, who holds each point and how far a capture has got, or who the turkey is,
and the kill feed reports flags taken, dropped, returned and captured, points
taken and each new turkey. A flag you carry doesn't show on your own screen;
the HUD says you have it.

## Vehicles

There are cars, tanks and planes. Vale has six cars, two tanks and two planes.
Medina gives each team two cars and a tank, and egypt one car. Walk up to a vehicle and press E
to get in. If a weapon is nearer, E takes the weapon instead. The first one in
drives and anyone else rides along, with no limit. E gets you out beside it.
When the driver gets out, the next one in takes the wheel.

**Car.** W drives, S brakes and then reverses, A and D steer, and the mouse
turns the camera around the car. On a gamepad the right trigger drives, the
left trigger reverses and the left stick steers.

**Tank.** Drives the same way but slower, and A and D turn it on the spot. Its
turret follows the mouse, and clicking fires a rocket where the crosshair is,
one every 3 seconds. It has 1500 health, so it takes three direct rocket hits.

**Plane.** Needs a run-up. Hold W down the runway and pull the mouse up once
it's moving fast. In the air it turns toward wherever you look and banks into
the turn. A and D roll it, S slows it down (and brakes on the ground), and
with neither held it cruises. Clicking fires a gun on each wing, as fast as a
rifle. The guns point where the nose does, which the `( )` marker shows while
the nose catches up with the crosshair. It has only 300 health. Fly near the
edge of the map and it turns back on its own. Jump out in the air and you
fall, but there's no fall damage. An empty plane glides down and lands itself.

On a gamepad, a tank's or plane's gun fires from the right bumper, since the
right trigger drives.

Vehicles are grey until someone drives them, then take the driver's colour.
They fly off ramps and land on their wheels or roll onto their roof, where
they stay. Nobody inside can be shot or fire their own weapons; shots hit the
vehicle instead. Hitting a wall faster than 10 m/s (36 km/h) damages it. When
a vehicle runs out of health it explodes, killing everyone inside, and comes
back at its spawner 15 s later. A vehicle going 6 m/s (about 22 km/h) or
faster kills anyone on foot it hits, which the kill feed shows as roadkill.
Slower ones pass through people.

## Spectating

Spectate from the connect screen (or `--spectate` on the command line) to
watch without playing. The same controls fly a free camera through walls:
move goes along the view, jump rises, crouch sinks and sprint goes faster.
Fire follows the next player and zoom the one before, going round every
player and back to the free camera. Interact flies free at once, and swap
(or the third-person key) switches between a player's own view and over
their shoulder.
