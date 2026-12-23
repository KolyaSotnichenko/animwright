extends SceneTree
## Plays exported clips and sprites in a running game, and prints what the game heard, line by line.

var heard := []


func _initialize() -> void:
	run()


func hear(what: StringName, clip: StringName) -> void:
	heard.append("%s@%s" % [what, clip])


func run() -> void:
	var knight: Node = load("res://characters/knight/Knight.glb").instantiate()
	root.add_child(knight)
	knight.get_node("AnimwrightEvents").event.connect(hear)
	var player: AnimationPlayer = knight.get_node("AnimationPlayer")
	var skeleton: Skeleton3D = knight.find_children("*", "Skeleton3D", true, false)[0]
	for clip in ["attack", "run", "death"]:
		heard.clear()
		player.play(clip)
		# A loop goes round once and stops just before its second end.
		await create_timer(player.get_animation(clip).length * (1.95 if clip == "run" else 1.1)).timeout
		player.stop()
		await process_frame
		print(clip, " ", " ".join(heard))

	# A clip must not keep anything of the one before it.
	player.play("idle")
	player.seek(0.0, true)
	print("root ", "back" if skeleton.get_bone_pose_position(0).length() < 0.001 else "astray")

	player.root_motion_track = NodePath("%s:root" % knight.get_path_to(skeleton))
	player.play("death")
	var gone := Vector3.ZERO
	while player.is_playing():
		await process_frame
		gone += player.get_root_motion_position()
	print("travel %.2f" % gone.length())

	var sprite: AnimatedSprite2D = load("res://sprites/sprites.tscn").instantiate()
	root.add_child(sprite)
	sprite.event.connect(hear)
	for clip in ["run", "attack", "attack"]:
		heard.clear()
		sprite.play(clip)
		if sprite.sprite_frames.get_animation_loop(clip):
			await create_timer(0.17).timeout
		else:
			await sprite.animation_finished
		print("sprite ", clip, " ", " ".join(heard))
	print("size ", sprite.sprite_frames.get_frame_texture("run", 0).get_size())
	quit()
