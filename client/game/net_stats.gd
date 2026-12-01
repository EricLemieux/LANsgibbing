extends RefCounted
## Frame and network timing for the debug text in the top left. Counts over
## one-second windows and publishes the totals when each one ends, so the
## numbers hold still long enough to read.

const P := preload("res://net/protocol.gd")
const WINDOW_USEC := 1_000_000

## Frames per second and frame times in ms over the last window.
var fps := 0
var frame_ms := 0.0
var max_frame_ms := 0.0
## Physics ticks and inputs sent per second. Both should be TICK_RATE.
var tick_hz := 0
var input_hz := 0
## Snapshots received per second, how many server ticks had none (the
## server sends one every tick, so these were lost or arrived out of order),
## and the longest wait between two, in ms.
var snapshot_hz := 0
var snapshots_lost := 0
var max_snapshot_gap_ms := 0.0

var _window_start := 0
var _frames := 0
var _frame_total := 0.0
var _frame_max := 0.0
var _ticks := 0
var _inputs := 0
var _snapshots := 0
var _lost := 0
var _gap_max := 0
var _last_snapshot_usec := 0
var _last_snapshot_tick := -1


## Once per drawn frame, with `_process`'s delta.
func frame(delta: float) -> void:
	_frames += 1
	_frame_total += delta
	_frame_max = maxf(_frame_max, delta)
	var now := Time.get_ticks_usec()
	if _window_start == 0:
		_window_start = now
	elif now - _window_start >= WINDOW_USEC:
		var secs := (now - _window_start) / 1e6
		fps = roundi(_frames / secs)
		frame_ms = _frame_total / _frames * 1000.0
		max_frame_ms = _frame_max * 1000.0
		tick_hz = roundi(_ticks / secs)
		input_hz = roundi(_inputs / secs)
		snapshot_hz = roundi(_snapshots / secs)
		snapshots_lost = _lost
		max_snapshot_gap_ms = _gap_max / 1000.0
		_window_start = now
		_frames = 0
		_frame_total = 0.0
		_frame_max = 0.0
		_ticks = 0
		_inputs = 0
		_snapshots = 0
		_lost = 0
		_gap_max = 0


## Once per physics tick, and whether it sent an input.
func tick(sent_input: bool) -> void:
	_ticks += 1
	if sent_input:
		_inputs += 1


func snapshot(server_tick: int) -> void:
	var now := Time.get_ticks_usec()
	_snapshots += 1
	if _last_snapshot_tick >= 0 and server_tick > _last_snapshot_tick:
		_lost += server_tick - _last_snapshot_tick - 1
		_gap_max = maxi(_gap_max, now - _last_snapshot_usec)
	_last_snapshot_tick = server_tick
	_last_snapshot_usec = now


## Forgets the last snapshot, so a new connection or map doesn't count the
## time in between as a gap.
func reset_snapshots() -> void:
	_last_snapshot_tick = -1
