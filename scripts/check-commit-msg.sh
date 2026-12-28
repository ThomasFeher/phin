#!/bin/sh
# check-commit-msg.sh — validate a git commit message against the repo
# convention in AGENTS.md ("# Commit messages").
#
# Usage: check-commit-msg.sh <message-file>
# Exit:  0 = message passes
#        1 = format violation (one-line reason on stderr)
#        2 = usage error
#
# Shared by .githooks/commit-msg (local enforcement) and
# .github/workflows/commit-messages.yml (CI backstop): D8-A — this file is
# the single source of truth; the hook and CI add no logic of their own.
# POSIX sh only (no bashisms); coreutils/awk/sed/grep only.
#
# Rules enforced (pinned by D1-D6 and D13; convention text in AGENTS.md):
#   - heading: <type>(<scope>): T<n>: <description> — scope and T<n>
#     optional; the whole heading is <= 72 characters (D3)
#   - types (D1):   build ci chore docs feat fix perf refactor revert
#                   style test
#   - scopes (D2):  proto core cli tui gui plugin docs plan state agents
#   - T<n> (D5-B): advisory — never required, but when present it must use
#     the canonical "T<n>: " element form (D3-C); hybrids are rejected
#   - description (D4): lowercase first word, no trailing period
#   - body (D6): optional; when present it must follow a blank line;
#     body content/wrap is advisory
#   - pass-through (D13): a first line starting "Merge ", "fixup! ",
#     "squash! ", or Revert " skips all checks; the revert: type is
#     checked like any other

set -u

# --- usage guard -------------------------------------------------------------

if [ "$#" -ne 1 ]; then
	printf 'usage: %s <message-file>\n' "$0" >&2
	exit 2
fi

msg_file=$1
if [ ! -f "$msg_file" ] || [ ! -r "$msg_file" ]; then
	printf 'error: cannot read message file: %s\n' "$msg_file" >&2
	exit 2
fi

# --- read and normalize the message -------------------------------------------
#
# - strip a trailing CR from every line (CRLF safety);
# - drop lines starting with '#' (git's comment char in editor-path message
#   files; the hook must strip them or the template comments are misread as
#   message content);
# - skip leading blank lines (git's own cleanup drops them too, and the
#   heading must be the first content line);
# - trailing blank lines carry no checkable information (the body check only
#   inspects the first line after the heading), so they need no stripping —
#   command substitution drops the file's final newline(s) anyway.

msg=$(awk '
	{
		sub(/\r$/, "")
		if ($0 ~ /^#/) next
		if (!started && $0 ~ /^[[:space:]]*$/) next
		started = 1
		print
	}
' "$msg_file")

if [ -z "$msg" ]; then
	printf 'no commit message heading\n' >&2
	exit 1
fi

# split into heading (first line) and body region (everything after it)
nl='
'
case $msg in
*"$nl"*)
	heading=${msg%%"$nl"*}
	body=${msg#*"$nl"}
	;;
*)
	heading=$msg
	body=
	;;
esac

# --- pass-through (D13): checked before every other check ----------------------
#
# git's mechanically generated merge/fixup/squash/revert messages cannot
# satisfy the heading format; let them through untouched.

case $heading in
'Merge '* | 'fixup! '* | 'squash! '* | 'Revert "'*)
	exit 0
	;;
esac

# --- heading shape --------------------------------------------------------------
#
# Accepted language (single alternation, D1/D2/D3/D5):
#   ^(build|ci|chore|docs|feat|fix|perf|refactor|revert|style|test)
#    (\((proto|core|cli|tui|gui|plugin|docs|plan|state|agents)\))?:
#    (T[0-9]+[a-z]?: )?.+
# It is parsed step by step so a failure can name the offending element;
# empty scope parens and a missing space after the colon fail the shape.

case $heading in
*':'*)
	prefix=${heading%%:*}
	rest=${heading#*:}
	;;
*)
	printf 'heading does not match "<type>(<scope>): <description>"\n' >&2
	exit 1
	;;
esac

case $prefix in
*'('*)
	has_scope=1
	type=${prefix%%(*}
	scope=${prefix#*(}
	case $scope in
	*')')
		scope=${scope%')'}
		;;
	*)
		printf 'scope parens are not closed: %s\n' "$prefix" >&2
		exit 1
		;;
	esac
	;;
*)
	has_scope=
	type=$prefix
	scope=
	;;
esac

case $type in
build | ci | chore | docs | feat | fix | perf | refactor | revert | style | test) ;;
*)
	printf "unknown type '%s'\n" "$type" >&2
	exit 1
	;;
esac

if [ -n "$has_scope" ]; then
	if [ -z "$scope" ]; then
		printf 'scope parens are empty; omit them entirely\n' >&2
		exit 1
	fi
	case $scope in
	proto | core | cli | tui | gui | plugin | docs | plan | state | agents) ;;
	*)
		printf "unknown scope '%s'\n" "$scope" >&2
		exit 1
		;;
	esac
fi

# the colon must be followed by a space before the description
case $rest in
' '*) desc=${rest# } ;;
*)
	printf 'missing space after ":" in heading\n' >&2
	exit 1
	;;
esac

# --- optional task-id element (D3-C, D5-B) --------------------------------------
#
# T<n> is advisory: its presence is never required. When it appears it must be
# the canonical "T<digits><optional letter>: " element; a bare "T3 ..." or
# "T: ..." hybrid at the start of the description is rejected.

if printf '%s' "$desc" | grep -Eq '^T[0-9]+[a-z]?: '; then
	task_elem=${desc%%: *}
	desc=${desc#"$task_elem": }
fi

case $desc in
T[0-9]* | T:*)
	printf 'task id must use the "T<n>: " form\n' >&2
	exit 1
	;;
esac

if [ -z "$desc" ]; then
	printf 'description must not be empty\n' >&2
	exit 1
fi

# --- length (D3): whole heading <= 72 characters, not bytes ----------------------
#
# wc -m counts characters only under a UTF-8 locale; under LC_ALL=C it
# degenerates to byte counting. C.UTF-8 is present on glibc >= 2.35 and on the
# ubuntu CI runners; history headings are overwhelmingly ASCII, where
# bytes == characters, so a host falling back to its ambient locale is
# benign in practice.

chars=$(printf '%s' "$heading" | LC_ALL=C.UTF-8 wc -m)
chars=$((chars))
if [ "$chars" -gt 72 ]; then
	printf 'heading over 72 chars (%s)\n' "$chars" >&2
	exit 1
fi

# --- description style (D4) --------------------------------------------------------

case $desc in
[A-Z]*)
	printf 'description must start lowercase\n' >&2
	exit 1
	;;
esac

case $desc in
*.)
	printf 'description must not end with a period\n' >&2
	exit 1
	;;
esac

# --- body separation (D6) -----------------------------------------------------------
#
# Body content and wrapping are advisory; the only machine-checked rule is
# that a non-empty body must not be glued to the heading: the line right
# after the heading must be blank. Extra blank lines are acceptable.

if [ -n "$body" ]; then
	body_first=${body%%"$nl"*}
	# an empty or whitespace-only first body line IS the blank separator;
	# anything else means the body is glued to the heading. (An empty
	# body_first must short-circuit: grep on empty input matches nothing.)
	if [ -n "$body_first" ] && ! printf '%s' "$body_first" | grep -q '^[[:space:]]*$'; then
		printf 'body not separated by a blank line\n' >&2
		exit 1
	fi
fi

exit 0