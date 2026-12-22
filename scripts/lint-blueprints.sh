#!/usr/bin/env bash
set -uo pipefail
shopt -s extglob

lint() {
    local skipped=$1
    shift
    local report clean
    report=$(blueprint-compiler lint "$@" 2>&1)
    clean=$(printf '%s\n' "$report" | sed -e 's/\x1b\[[0-9;]*m//g')
    if printf '%s\n' "$clean" | grep -E '^(warning|error)' | grep -vE "$skipped" > /dev/null; then
        printf '%s\n' "$report"
        return 1
    fi
}

status=0
lint scrollable_parent crates/!(glimpse-settings)/blueprints/*.blp || status=1
# The settings app has untitled groups, stepped adjustments, acronyms and literal values, which these rules reject.
lint 'scrollable_parent|adjustment_prop_order|missing_user_facing_text|avoid_all_caps|translate_display_string|use_unicode' \
    crates/glimpse-settings/blueprints/*.blp || status=1
exit $status
