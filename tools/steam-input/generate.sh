#!/usr/bin/env bash
# Writes data/steam-input/jellybean_<type>.vdf (PKG-13, KEY-10): Steam Input templates that
# turn a gamepad into the keys of Jellybean's default bindings. The structure copies the
# templates Steam ships (controller_base/templates/controller_neptune_wasd.vdf).
# Usage: tools/steam-input/generate.sh       (rewrites the files; layout_tests checks them)
set -euo pipefail
cd "$(dirname "$0")/../.."

T=$'\t'

# act INDENT BINDING...: one Full_Press activator pressing the given keys together.
act() {
  local i=$1 b
  shift
  printf '%s"activators"\n%s{\n%s%s"Full_Press"\n%s%s{\n%s%s%s"bindings"\n%s%s%s{\n' \
    "$i" "$i" "$i" "$T" "$i" "$T" "$i" "$T" "$T" "$i" "$T" "$T"
  for b in "$@"; do printf '%s%s%s%s"binding"\t\t"key_press %s"\n' "$i" "$T" "$T" "$T" "$b"; done
  printf '%s%s%s}\n%s%s%s"settings"\n%s%s%s{\n%s%s%s%s"repeat_rate"\t\t"99"\n%s%s%s}\n%s%s}\n%s}\n' \
    "$i" "$T" "$T" "$i" "$T" "$T" "$i" "$T" "$T" "$i" "$T" "$T" "$T" "$i" "$T" "$T" "$i" "$T" "$i"
}

# input INDENT NAME KEY...: one named input bound to the keys (none: left unbound).
input() {
  local i=$1 name=$2
  shift 2
  printf '%s"%s"\n%s{\n' "$i" "$name" "$i"
  if (($# > 0)); then
    act "$i$T" "$@"
  else
    printf '%s%s"activators"\n%s%s{\n%s%s%s"Full_Press"\n%s%s%s{\n%s%s%s%s"bindings"\n%s%s%s%s{\n%s%s%s%s}\n%s%s%s}\n%s%s}\n' \
      "$i" "$T" "$i" "$T" "$i" "$T" "$T" "$i" "$T" "$T" "$i" "$T" "$T" "$T" "$i" "$T" "$T" "$T" "$i" "$T" "$T" "$T" "$i" "$T" "$T" "$i" "$T"
  fi
  printf '%s}\n' "$i"
}

group() { # group ID MODE SETTINGS... then inputs on stdin
  printf '\t"group"\n\t{\n\t\t"id"\t\t"%s"\n\t\t"mode"\t\t"%s"\n\t\t"inputs"\n\t\t{\n' "$1" "$2"
  cat
  printf '\t\t}\n'
  if [[ -n ${3:-} ]]; then printf '\t\t"settings"\n\t\t{\n\t\t\t%s\n\t\t}\n' "$3"; fi
  printf '\t}\n'
}

body() { # body TYPE
  cat <<HEAD
"controller_mappings"
{
	"version"		"3"
	"game"		"Jellybean"
	"title"		"#Title"
	"description"		"#Description"
	"controller_type"		"$1"
	"major_revision"		"0"
	"minor_revision"		"0"
	"localization"
	{
		"english"
		{
			"Title"		"Jellybean"
			"Description"		"Moves around Jellybean with the D-pad and left stick, A selects, B goes back, X plays and pauses, Y opens options, Start opens the menu, the bumpers pick the previous and next item and the triggers seek."
		}
	}
HEAD
  {
    input $'\t\t\t' button_a RETURN
    input $'\t\t\t' button_b ESCAPE
    input $'\t\t\t' button_x SPACE
    input $'\t\t\t' button_y O
  } | group 0 four_buttons '"button_size"		"17994"
			"button_dist"		"19994"'
  {
    input $'\t\t\t' dpad_north UP_ARROW
    input $'\t\t\t' dpad_south DOWN_ARROW
    input $'\t\t\t' dpad_east RIGHT_ARROW
    input $'\t\t\t' dpad_west LEFT_ARROW
  } | group 3 dpad '"edge_binding_radius"		"24996"'
  input $'\t\t\t' edge LEFT_CONTROL LEFT_ARROW | group 4 trigger
  input $'\t\t\t' edge LEFT_CONTROL RIGHT_ARROW | group 5 trigger
  {
    input $'\t\t\t' dpad_north UP_ARROW
    input $'\t\t\t' dpad_south DOWN_ARROW
    input $'\t\t\t' dpad_east RIGHT_ARROW
    input $'\t\t\t' dpad_west LEFT_ARROW
  } | group 7 dpad '"edge_binding_radius"		"24996"'
  {
    input $'\t\t\t' button_escape ESCAPE
    input $'\t\t\t' button_menu F10
    input $'\t\t\t' left_bumper LEFT_SHIFT P
    input $'\t\t\t' right_bumper LEFT_SHIFT N
    input $'\t\t\t' button_back_left
    input $'\t\t\t' button_back_right
    input $'\t\t\t' button_back_left_upper
    input $'\t\t\t' button_back_right_upper
  } | group 6 switches
  cat <<TAIL
	"preset"
	{
		"id"		"0"
		"name"		"Default"
		"group_source_bindings"
		{
			"6"		"switch active"
			"0"		"button_diamond active"
			"3"		"joystick active"
			"4"		"left_trigger active"
			"5"		"right_trigger active"
			"7"		"dpad active"
		}
	}
	"settings"
	{
		"left_trackpad_mode"		"0"
		"right_trackpad_mode"		"0"
	}
}
TAIL
}

for type in neptune xboxone generic; do
  body "controller_$type" >"data/steam-input/jellybean_$type.vdf"
  echo "data/steam-input/jellybean_$type.vdf"
done
