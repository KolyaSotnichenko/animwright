@tool
extends EditorScenePostImport
## Godot runs this after it has imported the GLB beside it. It sets which clips repeat, adds their
## events, and writes to imported.json how close the result is to what Animwright made.

const EVENTS := "AnimwrightEvents"
## Centimetres. Rounding stays far below this.
const TOLERANCE := 0.5

var folder: String


func _post_import(scene: Node) -> Object:
	folder = get_source_file().get_base_dir()
	var file := _read_glb(get_source_file())
	var manifest: Variant = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join("animwright.json")))
	var about: Dictionary = file.get("asset", {}).get("extras", {}).get("animwright", {})
	var problems: Array[String] = []
	var clips: Array[Dictionary] = []

	var players := scene.find_children("*", "AnimationPlayer", true, false)
	if players.is_empty():
		problems.append("Godot made no AnimationPlayer")
	else:
		var player: AnimationPlayer = players[0]
		var events := Node.new()
		events.name = EVENTS
		events.set_script(load(folder.path_join("animwright_events.gd")))
		scene.add_child(events)
		events.owner = scene
		var top := player.get_node(player.root_node)
		var path := top.get_path_to(events)
		var skeletons := scene.find_children("*", "Skeleton3D", true, false)
		for animation: Dictionary in file.get("animations", []):
			var clip: Dictionary = animation.get("extras", {}).get("animwright", {})
			var report := {"name": animation["name"], "events": [], "problems": []}
			clips.append(report)
			var found := _find(player, animation["name"])
			if found.is_empty():
				report["problems"].append("Godot has no such animation")
				continue
			var made := player.get_animation(found)
			_add_events(made, found, clip, path, report)
			var wanted := _wanted(manifest, animation["name"])
			if skeletons.size() == 1 and not wanted.is_empty():
				_measure(scene, skeletons[0], made, clip, wanted, report)
		if skeletons.size() != 1:
			problems.append("expected one skeleton, Godot made %d" % skeletons.size())
		elif manifest is Dictionary:
			_check_model(scene, skeletons[0], manifest, problems)
	_write(about, clips, problems)
	return scene


## The text part of a GLB.
func _read_glb(path: String) -> Dictionary:
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return {}
	file.seek(12)
	var size := file.get_32()
	file.seek(20)
	var text: Variant = JSON.parse_string(file.get_buffer(size).get_string_from_utf8())
	return text if text is Dictionary else {}


## Godot takes "loop" and "cycle" at the end of a name for a setting, and may cut it off.
func _find(player: AnimationPlayer, wanted: String) -> StringName:
	if player.has_animation(wanted):
		return wanted
	for ending: String in ["loop", "cycle"]:
		var short := wanted.substr(0, wanted.length() - ending.length() - 1)
		if wanted.to_lower().ends_with(ending) and player.has_animation(short):
			return short
	return &""


func _wanted(manifest: Variant, clip: String) -> Dictionary:
	if manifest is Dictionary:
		for item: Dictionary in manifest["clips"]:
			if item["name"] == clip:
				return item
	return {}


func _add_events(made: Animation, name: StringName, clip: Dictionary, path: NodePath, report: Dictionary) -> void:
	made.loop_mode = Animation.LOOP_LINEAR if clip.get("loop", false) else Animation.LOOP_NONE
	var length: float = clip["frames"] / clip["fps"]
	if absf(made.length - length) > 0.001:
		report["problems"].append("it lasts %.3f s, not %.3f s" % [made.length, length])
	var events: Array = clip.get("events", [])
	if events.is_empty():
		return
	var track := made.add_track(Animation.TYPE_METHOD)
	made.track_set_path(track, path)
	var last_time := -1.0
	for event: Dictionary in events:
		# A track holds one key at a time, so an event beside another one comes a moment later.
		var time := maxf(event["time"], last_time + 0.0005)
		last_time = time
		made.track_insert_key(track, time, {"method": &"tell", "args": [StringName(event["name"]), name]})
	for key in made.track_get_key_count(track):
		var args: Array = made.track_get_key_value(track, key)["args"]
		report["events"].append("%s at frame %d" % [args[0], roundi(made.track_get_key_time(track, key) * clip["fps"])])
	if made.track_get_key_count(track) != events.size():
		report["problems"].append("some events were lost")


## Importers may replace dots and other signs in names of bones.
func _plain(name: String) -> String:
	var out := ""
	for c in name.to_lower():
		if c.is_valid_identifier() and c != "_" or c.is_valid_int():
			out += c
	return out


func _bones(skeleton: Skeleton3D) -> Dictionary:
	var out := {}
	for i in skeleton.get_bone_count():
		out[_plain(skeleton.get_bone_name(i))] = i
	return out


## The scene is not in a tree yet, so nothing else adds this up.
func _to_scene(node: Node, scene: Node) -> Transform3D:
	var out := Transform3D.IDENTITY
	while node != null:
		if node is Node3D:
			out = node.transform * out
		node = null if node == scene else node.get_parent()
	return out


func _vector(numbers: Array) -> Vector3:
	return Vector3(numbers[0], numbers[1], numbers[2])


## Godot's own sum of the poses is not brought up to date during an import.
func _pose(skeleton: Skeleton3D, bone: int) -> Transform3D:
	var out := Transform3D.IDENTITY
	while bone >= 0:
		out = skeleton.get_bone_pose(bone) * out
		bone = skeleton.get_bone_parent(bone)
	return out


func _measure(scene: Node, skeleton: Skeleton3D, made: Animation, clip: Dictionary, wanted: Dictionary, report: Dictionary) -> void:
	var above := _to_scene(skeleton, scene)
	var bones := _bones(skeleton)
	var worst := -1.0
	var place := ""
	for sample: Dictionary in wanted["joints"]:
		var time := minf(sample["frame"] / clip["fps"], made.length)
		for track in made.get_track_count():
			var bone := skeleton.find_bone(made.track_get_path(track).get_concatenated_subnames())
			if bone < 0:
				continue
			match made.track_get_type(track):
				Animation.TYPE_POSITION_3D:
					skeleton.set_bone_pose_position(bone, made.position_track_interpolate(track, time))
				Animation.TYPE_ROTATION_3D:
					skeleton.set_bone_pose_rotation(bone, made.rotation_track_interpolate(track, time))
				Animation.TYPE_SCALE_3D:
					skeleton.set_bone_pose_scale(bone, made.scale_track_interpolate(track, time))
		for joint: String in sample["at"]:
			var bone: int = bones.get(_plain(joint), -1)
			if bone < 0:
				report["problems"].append("the skeleton has no bone " + joint)
				continue
			var now := (above * _pose(skeleton, bone)).origin
			var off := now.distance_to(_vector(sample["at"][joint])) * 100.0
			if off > worst:
				worst = off
				place = "%s, frame %d" % [joint, sample["frame"]]
	skeleton.reset_bone_poses()
	if worst >= 0.0:
		report["off_by"] = worst
		report["off_where"] = place
		if worst > TOLERANCE:
			report["problems"].append("the pose differs from Animwright's")


## The joints say nothing about a mesh that lies turned or in another size.
func _check_model(scene: Node, skeleton: Skeleton3D, manifest: Dictionary, problems: Array[String]) -> void:
	var bones := _bones(skeleton)
	for bone: String in manifest["bones"]:
		if not bones.has(_plain(bone)):
			problems.append("the skeleton has no bone " + bone)
	var box := AABB()
	var first := true
	for mesh: MeshInstance3D in scene.find_children("*", "MeshInstance3D", true, false):
		if mesh.skin == null or mesh.mesh == null:
			continue
		var bone := mesh.skin.get_bind_bone(0)
		if bone < 0:
			bone = skeleton.find_bone(mesh.skin.get_bind_name(0))
		var rest := _to_scene(skeleton, scene) * skeleton.get_bone_global_rest(bone) * mesh.skin.get_bind_pose(0)
		var part := rest * mesh.mesh.get_aabb()
		box = part if first else box.merge(part)
		first = false
	var low := _vector(manifest["corners"][0]).min(_vector(manifest["corners"][1]))
	var high := _vector(manifest["corners"][0]).max(_vector(manifest["corners"][1]))
	var off := maxf((box.position - low).abs()[(box.position - low).abs().max_axis_index()], (box.end - high).abs()[(box.end - high).abs().max_axis_index()])
	if first or off * 100.0 > TOLERANCE:
		problems.append("the model lies in %s, not from %s to %s" % [box, low, high])


func _write(about: Dictionary, clips: Array[Dictionary], problems: Array[String]) -> void:
	for clip in clips:
		for problem: String in clip["problems"]:
			push_error("Animwright: %s: %s" % [clip["name"], problem])
	for problem in problems:
		push_error("Animwright: " + problem)
	var result := {
		"id": int(about.get("id", 0)),
		"engine": "Godot " + Engine.get_version_info()["string"],
		"clips": clips,
		"problems": problems,
	}
	var file := FileAccess.open(folder.path_join("imported.json"), FileAccess.WRITE)
	if file != null:
		file.store_string(JSON.stringify(result, "  "))
