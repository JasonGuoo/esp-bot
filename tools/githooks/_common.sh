# Sourced by the hooks. Local and bypassable: --no-verify or ESPBOT_SKIP_HOOKS=1.
if [ "${ESPBOT_SKIP_HOOKS:-}" = "1" ]; then
    echo "esp-bot hook: skipped (ESPBOT_SKIP_HOOKS=1)" >&2
    exit 0
fi
ROOT=$(git rev-parse --show-toplevel) || exit 1
