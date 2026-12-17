#!/bin/sh

set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

QUICK=""
ONLY=""
while [ $# -gt 0 ]; do
  case "$1" in
    --quick) QUICK=1 ;;
    --only) [ $# -gt 1 ] || { echo "selftest: --only needs a name; see --list" >&2; exit 64; }; ONLY="$2"; shift ;;
    --list) grep -o 'section("[a-z-]*"' src/selftest.ts | cut -d'"' -f2; exit 0 ;;
    *) echo "usage: selftest.sh [--quick] [--only <name>[,<name>...]] [--list]" >&2; exit 64 ;;
  esac
  shift
done

[ -n "${MAGNESIUM_HEADLESS_HOST:-}" ] || unset MAGNESIUM_TEST_CLOCK

if [ -z "$QUICK" ]; then
  npx tauri build --debug --no-bundle >/dev/null 2>&1 || {
    echo "the window did not build; run: npx tauri build --debug --no-bundle" >&2
    exit 1
  }
fi

RUNTIME=${MAGNESIUM_TEST_BINARY:-}
[ -n "$RUNTIME" ] || RUNTIME=$(sh scripts/window-build.sh --debug-runtime)
echo "selftest: the runtime is $RUNTIME" >&2

WORK=$(mktemp -d "${TMPDIR:-/tmp}/magnesium-window-check.XXXXXX")
WIN_PID=""
cleanup() {
  if [ -n "$WIN_PID" ]; then
    kill "$WIN_PID" 2>/dev/null || true
    sleep 0.2
    kill -9 "$WIN_PID" 2>/dev/null || true
  fi
  [ -n "${MAGNESIUM_KEEP_WORK:-}" ] || rm -rf "$WORK"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
mkdir -p "$WORK/Demo-Course" "$WORK/home" "$WORK/window" "$WORK/agent"

cat > "$WORK/claude" <<EOF
#!/bin/sh
export STAND_IN_LOG='$WORK/agent.log'
export STAND_IN_STATE='$WORK/agent'
exec python3 '$ROOT/crates/core/tests/stand_in_agent.py' "\$@"
EOF
chmod +x "$WORK/claude"

cat > "$WORK/magnesium" <<EOF
#!/bin/sh
HOME='$WORK/home' exec '$RUNTIME' "\$@"
EOF
chmod +x "$WORK/magnesium"
(cd "$WORK/Demo-Course" && "$WORK/magnesium" init --json >/dev/null 2>&1) || true
export MAGNESIUM_APP_RUNTIME="$WORK/magnesium"

mkdir -p "$WORK/Demo-Course/Study/materials"
{
  printf '# Week 1 notes\n\n'
  for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24; do printf 'Paragraph %s of the notes, a line of plain words about samples and their means.\n\n' "$n"; done
  printf 'The standard error is the *spread* of the sample mean from sample to sample.\n'
} > "$WORK/Demo-Course/Study/materials/Week 1 notes.md"
python3 -I - "$WORK/Demo-Course/Study/materials/Week 1 slides.pdf" <<'PY'
import sys
objs = []
def add(body):
    objs.append(body)
    return len(objs)
font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
words = ["Selectable words on page one", "Selectable words on page two"]
parent = len(objs) + 1 + 2 * len(words)
kids = []
for line in words:
    stream = "BT /F1 24 Tf 72 700 Td (%s) Tj ET" % line
    content = add("<< /Length %d >>\nstream\n%s\nendstream" % (len(stream), stream))
    kids.append(add("<< /Type /Page /Parent %d 0 R /MediaBox [0 0 612 792] /Contents %d 0 R /Resources << /Font << /F1 %d 0 R >> >> >>" % (parent, content, font)))
add("<< /Type /Pages /Kids [%s] /Count %d >>" % (" ".join("%d 0 R" % k for k in kids), len(kids)))
catalog = add("<< /Type /Catalog /Pages %d 0 R >>" % parent)
body = "%PDF-1.4\n"
offsets = []
for n, obj in enumerate(objs, 1):
    offsets.append(len(body))
    body += "%d 0 obj\n%s\nendobj\n" % (n, obj)
xref = len(body)
body += "xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1) + "".join("%010d 00000 n \n" % o for o in offsets)
body += "trailer\n<< /Size %d /Root %d 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, catalog, xref)
open(sys.argv[1], "wb").write(body.encode("latin-1"))
PY

[ -z "$ONLY" ] || printf '%s\n' "$ONLY" > "$WORK/Demo-Course/selftest-only.txt"

MAGNESIUM_APP_SELFTEST="$WORK/report.json" \
MAGNESIUM_APP_AGENT="$WORK/claude" \
MAGNESIUM_APP_HOME="$WORK/window" \
MAGNESIUM_APP_FOLDER="$WORK/Demo-Course" \
  "${MAGNESIUM_APP_BIN:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/magnesium-window}" >"$WORK/window.log" 2>&1 &
WIN_PID=$!
wait "$WIN_PID" || true
WIN_PID=""

if [ ! -f "$WORK/report.json" ]; then
  echo "the window wrote no report. Its output:" >&2
  tail -20 "$WORK/window.log" >&2
  exit 1
fi
cat "$WORK/report.json"
echo
grep -q '"ok": true' "$WORK/report.json"
