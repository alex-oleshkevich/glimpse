#!/usr/bin/env bash
set -euo pipefail

binaries=" ${GLIMPSE_BINARIES:?set by the justfile; run through just} "
lock=data/systemd/glimpse-lock.service

noise='is not executable: No such file or directory|^Configuration file .* is marked'
if systemd-analyze --user verify data/systemd/*.service data/systemd/*.target 2>&1 | grep -Ev "$noise" | grep .; then
    exit 1
fi

for f in data/systemd/*.service; do
    bin=$(grep -m1 -oE '^ExecStart=[^ ]+' "$f" | sed 's|.*/||')
    case "$binaries" in
        *" $bin "*) ;;
        *) echo "$f: ExecStart names '$bin', which is not a shipped binary"; exit 1 ;;
    esac
done

for key in $(sed -n '/^\[Service\]/,/^\[/p' "$lock" | grep -oE '^[A-Za-z]+=' | tr -d '='); do
    case " Type TimeoutStartSec ExecCondition ExecStart ExecReload Restart RestartSec " in
        *" $key "*) ;;
        *) echo "$lock: [Service] carries $key= — sandboxing breaks PAM, see README"; exit 1 ;;
    esac
done

grep -qxF 'ExecCondition=/usr/bin/test -S ${XDG_RUNTIME_DIR}/${WAYLAND_DISPLAY}' "$lock" || {
    echo "$lock: missing the ExecCondition= that stops the restart loop once the display is gone"; exit 1;
}
if grep -qE '^(BindsTo|Conflicts|Requires|Requisite)=' "$lock"; then
    echo "$lock: a Requires-class or Conflicts= edge can stop the locker mid-lock"; exit 1
fi
if grep -E '^PartOf=' "$lock" | grep -qv '^PartOf=graphical-session.target$'; then
    echo "$lock: PartOf= anything but graphical-session.target can stop the locker mid-lock"; exit 1
fi
members="glimpse-panel glimpse-wallpaper glimpse-sunset glimpse-notifications glimpse-settings-daemon glimpse-agents glimpse-launcher"
target=data/systemd/glimpse-session.target
for member in $members; do
    unit="data/systemd/$member.service"
    grep -qx 'PartOf=glimpse-session.target' "$unit" || {
        echo "$unit: missing PartOf=glimpse-session.target"; exit 1;
    }
    grep -Eq "^Wants=.*${member}\.service" "$target" || {
        echo "$target: missing Wants=$member.service"; exit 1;
    }
    grep -Eq "^PropagatesReloadTo=.*${member}\.service" "$target" || {
        echo "$target: missing PropagatesReloadTo=$member.service"; exit 1;
    }
done
grep -Eq '^Wants=.*glimpse-lock\.service' "$target" || {
    echo "$target: missing Wants=glimpse-lock.service, nothing else starts the locker"; exit 1;
}
if grep -v '^Wants=' "$target" | grep -q 'glimpse-lock\.service'; then
    echo "$target: the locker may only be wanted, any stronger edge can stop it mid-lock"; exit 1
fi
if grep -l '^WantedBy=graphical-session.target$' data/systemd/*.service | grep .; then
    echo "member service is directly enabled by graphical-session.target"; exit 1
fi
grep -qx 'WantedBy=graphical-session.target' "$target" || {
    echo "$target: not enabled by graphical-session.target"; exit 1;
}
propagated=" $(grep -m1 '^PropagatesReloadTo=' "$target" | cut -d= -f2-) "
for unit in data/systemd/*.service; do
    name=$(basename "$unit")
    grep -qx 'PartOf=glimpse-session.target' "$unit" || continue
    reloads=$(grep -c '^ExecReload=' "$unit" || true)
    case "$propagated" in
        *" $name "*) [ "$reloads" -gt 0 ] || {
            echo "$unit: in PropagatesReloadTo but has no ExecReload=, so systemd skips the reload"; exit 1;
        } ;;
        *) [ "$reloads" -eq 0 ] || {
            echo "$target: $name has ExecReload= but is missing from PropagatesReloadTo"; exit 1;
        } ;;
    esac
done

echo "units ok"
