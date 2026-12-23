extends Node
## Tells the game about the moments that Animwright's clips promise.
##
## Connect it in the editor, or in code:
## [codeblock]
## $Knight/AnimwrightEvents.event.connect(func(name, clip): print(name, " in ", clip))
## [/codeblock]

## [param name] is "Hit" when a strike lands, and "Step_L" or "Step_R" when that foot comes down.
signal event(name: StringName, clip: StringName)


func tell(what: StringName, clip: StringName) -> void:
	event.emit(what, clip)
