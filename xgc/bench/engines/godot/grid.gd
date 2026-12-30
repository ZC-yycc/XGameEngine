extends Node3D

var eye := Camera3D.new()
var objects: Array[MeshInstance3D] = []
var origins := PackedVector3Array()


func place(frame: int, rows: int, moving: bool) -> void:
	var dx := (absi(frame % 60 - 30) - 15) * .002 * rows
	eye.position = Vector3(dx, 0, rows)
	if moving:
		for i in objects.size():
			var p := origins[i]
			p.y += (absi((frame + i) % 24 - 12) - 6) * .02
			objects[i].position = p


func _ready() -> void:
	var dir := OS.get_environment("GRID_DIR")
	var sun := DirectionalLight3D.new()
	add_child(sun)
	sun.look_at(Vector3(.5, -1, -1))
	eye.fov = 60
	eye.near = .25
	eye.far = 4000
	eye.environment = Environment.new()
	eye.environment.background_mode = Environment.BG_COLOR
	eye.environment.background_color = Color.BLACK
	eye.environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	eye.environment.ambient_light_color = Color(.06, .06, .08).linear_to_srgb()
	add_child(eye)
	var mat := StandardMaterial3D.new()
	mat.roughness = .45
	var box := BoxMesh.new()
	box.material = mat
	var size := get_window().size
	var device := FileAccess.open(dir + "/device.txt", FileAccess.WRITE)
	device.store_line("%s %s %s %dx%d vsync=%d %s" % [
		Engine.get_version_info().string, RenderingServer.get_video_adapter_name(),
		RenderingServer.get_current_rendering_driver_name(), size.x, size.y,
		DisplayServer.window_get_vsync_mode(), RenderingServer.get_current_rendering_method()])
	device.close()
	for line in FileAccess.get_file_as_string(dir + "/plan.txt").split("\n", false):
		var a := PackedInt32Array()
		for field in line.split(" "):
			a.append(field.to_int())
		var n := a[0]
		var cols := a[2]
		var rows := a[3]
		var warm := a[4]
		var samples := a[5]
		var path := dir + "/%d-%d" % [n, a[1]]
		var begin := Time.get_ticks_usec()
		var batch: MultiMeshInstance3D
		if a[1] == 2:
			batch = MultiMeshInstance3D.new()
			batch.multimesh = MultiMesh.new()
			batch.multimesh.transform_format = MultiMesh.TRANSFORM_3D
			batch.multimesh.mesh = box
			batch.multimesh.instance_count = n
			batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			add_child(batch)
		else:
			objects.resize(n)
			origins.resize(n)
		for i in n:
			@warning_ignore("integer_division")
			var p := Vector3(i % cols - (cols - 1) * .5, i / cols - (rows - 1) * .5, 0)
			if batch:
				batch.multimesh.set_instance_transform(i, Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * .72), p))
				continue
			var item := MeshInstance3D.new()
			item.mesh = box
			item.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			item.scale = Vector3.ONE * .72
			origins[i] = p
			item.position = origins[i]
			add_child(item)
			objects[i] = item
		var setup := Time.get_ticks_usec() - begin
		var stamps := PackedInt64Array()
		var updates := PackedInt64Array()
		stamps.resize(samples + 1)
		updates.resize(samples)
		for f in warm + samples:
			var start := Time.get_ticks_usec()
			place(f, rows, a[1] == 1)
			if f >= warm:
				stamps[f - warm] = start
				updates[f - warm] = Time.get_ticks_usec() - start
			await get_tree().process_frame
		stamps[samples] = Time.get_ticks_usec()
		place(0, rows, a[1] == 1)
		await RenderingServer.frame_post_draw
		var view := get_viewport()
		var calls := view.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE, Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME)
		var primitives := view.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE, Viewport.RENDER_INFO_PRIMITIVES_IN_FRAME)
		if primitives < n * 12:
			push_error("Missing primitives: %d" % primitives)
			get_tree().quit(1)
			return
		view.get_texture().get_image().save_png(path + ".png")
		var file := FileAccess.open(path + ".csv", FileAccess.WRITE)
		file.store_line("%d,%d" % [setup, calls])
		for i in samples:
			file.store_line("%d,%d" % [stamps[i+1] - stamps[i], updates[i]])
		file.close()
		# 在下一档开始前释放上一档的节点，不把清理时间计入帧间隔。
		if batch:
			batch.queue_free()
		for i in range(objects.size() - 1, -1, -1):
			objects[i].queue_free()
		objects.clear()
		await get_tree().process_frame
		await get_tree().process_frame
	get_tree().quit()
