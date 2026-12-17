#!/usr/bin/env bash
# Offline acceptance for a known, correctly recognized Parakeet 110M recording.
set -euo pipefail
umask 077
if (( $# < 5 || $# > 6 )); then
    echo "Usage: $0 EXECUTABLE MODEL_DIRECTORY WAV REFERENCE_TEXT NEW_RESULT_DIRECTORY [DESKTOP_FILE]" >&2
    exit 2
fi
unset GROQ_API_KEY OPENAI_API_KEY
# Preserve the installed launcher link to exercise the normal search for libraries.
exe=$(realpath --no-symlinks -e -- "$1")
weights=$(realpath -e -- "$2")
wav=$(realpath -e -- "$3")
reference=$(realpath -e -- "$4")
[[ -x "$exe" && -f "$weights/receipt.json" && -s "$wav" && -s "$reference" ]]
if [[ -n $(find "$weights" -type l -print -quit) ]]; then
    echo "Use a copy of the test model without symlinks." >&2
    exit 2
fi
if (( $# == 6 )); then
    desktop-file-validate "$6"
fi
mkdir -- "$5"
out=$(realpath -e -- "$5")
scratch=$(mktemp -d /tmp/caelum-test.XXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
profile="$scratch/profile"
app=("$exe" --profile "$profile" --input-wav "$wav")
"${app[@]}" --version | tee "$out/version.txt"
"${app[@]}" init >/dev/null
config="$profile/config/config.toml"
[[ $(stat -c %a "$config") == 600 ]]
sed -i 's/^check_updates = .*/check_updates = false/; s/^local_timeout_seconds = .*/local_timeout_seconds = 600.0/' "$config"
grep -qx 'check_updates = false' "$config"
grep -qx 'fallback = "none"' "$config"
"${app[@]}" models list >"$out/models.txt"
grep -q '^parakeet-v3[[:space:]]' "$out/models.txt"

# Linux must be able to resolve a fallback even without a font package.
# Keep the test configuration private to the test process.
if [[ ${CAELUM_TEST_NO_SYSTEM_FONTS:-0} == 1 ]]; then
    mkdir "$scratch/empty-fonts" "$scratch/font-cache"
    export FONTCONFIG_FILE="$scratch/fonts.conf"
    printf '<fontconfig><dir>%s</dir><cachedir>%s</cachedir></fontconfig>\n' \
        "$scratch/empty-fonts" "$scratch/font-cache" >"$FONTCONFIG_FILE"
    fc-list >"$out/system-fonts.txt"
    [[ ! -s "$out/system-fonts.txt" ]]
fi

# Start a fresh X server. Never search the user's open windows or use live input.
env -u WAYLAND_DISPLAY xvfb-run -a -s '-screen 0 1240x840x24 -nolisten tcp' \
    bash -s -- "$out" "${app[@]}" <<'DISPLAY_TEST'
set -euo pipefail
out=$1
shift
"$@" app >"$out/desktop.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
windows=$(timeout 120 xdotool search --sync --onlyvisible --name 'Caelum')
window=${windows%%$'\n'*}
xdotool windowsize "$window" 1024 722
sleep "${CAELUM_PAINT_SECONDS:-4}"
xwininfo -id "$window" >"$out/geometry.txt"
xwd -silent -id "$window" -out "$out/setup.xwd"
"$@" control status >"$out/status.json"
jq -e '.running and (.pending_audio | not)' "$out/status.json" >/dev/null
"$@" control shutdown >/dev/null
for _ in {1..45}; do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 1
done
if kill -0 "$pid" 2>/dev/null; then
    echo "Timed out waiting for the test window to exit." >&2
    exit 1
fi
wait "$pid"
trap - EXIT
DISPLAY_TEST

mkdir -p "$profile/data/models"
cp -R --preserve=timestamps -- "$weights" "$profile/data/models/parakeet-110m"
chmod -R u+rwX,go-rwx "$profile/data/models"
"${app[@]}" models verify parakeet-110m >"$out/model.json"
jq -e '.ok == true' "$out/model.json" >/dev/null
jq -n --arg audio "$wav" --arg reference "$reference" \
    '[{id:"smoke",audio:$audio,reference:$reference}]' >"$scratch/sample.json"
timeout 780 "${app[@]}" benchmark "$scratch/sample.json" --engine local --model parakeet-110m \
    --device cpu --threads 2 --repeat 1 --output "$out/replay.json"
jq -e '
    .engine == "local" and .model == "parakeet-110m" and
    .device == "cpu" and (.runs | length) == 1 and
    (.runs[0] | .error == false and .empty_output == false and
     .http_calls == 0 and .uploaded_audio_bytes == 0 and
     .raw_wer == 0 and .final_wer == 0 and .word_timestamps > 0)
' "$out/replay.json" >/dev/null
echo "Verified offline speech and desktop control. Inspect $out/setup.xwd for visible content."
