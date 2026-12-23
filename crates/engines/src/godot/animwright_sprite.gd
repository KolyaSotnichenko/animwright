extends AnimatedSprite2D
## Shows Animwright's sprites and tells the game about the moments that the clips promise.

## [param name] is "Hit" when a strike lands, and "Step_L" or "Step_R" when that foot comes down.
## [param clip] is the animation, such as "attack_down_left".
signal event(name: StringName, clip: StringName)

## Frames with events, for each animation.
@export var events := {}


func _ready() -> void:
	frame_changed.connect(_tell)


func _tell() -> void:
	if is_playing():
		for what: String in events.get(String(animation), {}).get(frame, []):
			event.emit(what, animation)
