#!/usr/bin/env bash
# Builds Study/<target>/papers/<Name>.pdf and <Name>-KEY.pdf from src/<Name>-body.tex.
#
#   bash Study/<target>/papers/src/build.sh            builds every paper
#   bash Study/<target>/papers/src/build.sh Diagnostic builds one paper
#
# LaTeX can set a line wider than its column. Each one is named, with where it ends:
#   CUT LINE        off the page or in its last quarter inch. The PDF is not written.
#   UNCHECKED LINE  the script cannot tell where. The PDF is not written.
#   wide line       in the margin, or beside other text. The PDF is written.

set -u

src="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="$(dirname "$src")"
if ! command -v tectonic >/dev/null 2>&1; then
  echo "build.sh: tectonic is not on PATH" >&2
  exit 127
fi
if [ "$#" -eq 0 ]; then
  for body in "$src"/*-body.tex; do
    [ -e "$body" ] && set -- "$@" "$(basename "$body" -body.tex)"
  done
fi
if [ "$#" -eq 0 ]; then
  echo "build.sh: no <Name>-body.tex files in $src" >&2
  exit 1
fi
work="$(mktemp -d)"
wrapped=""
trap 'rm -rf "$work"; [ -z "$wrapped" ] || rm -f "$wrapped"' EXIT

wrapper() {
  [ "$2" = key ] && printf '%s\n' '\def\SHOWKEY{1}'
  cat <<'TEX'
\input{preamble}
\makeatletter
\ifdefined\PrepareCutFile
  \def\PrepareCutFile{\count@=\inputlineno
    \loop\ifnum\count@>\z@
      \immediate\write\CommentStream{\@percentchar}\advance\count@\m@ne
    \repeat}
\fi
\makeatother
\begin{document}
\showboxdepth=0
\typeout{build.sh page: \the\paperwidth\space\the\dimexpr1in+\hoffset+\oddsidemargin+\textwidth\relax}
TEX
  printf '\\input{%s-body}\n\\typeout{build.sh body read}%%\n\\end{document}\n' "$1"
}

name_wide_lines() {
  awk -v pdf="$3" -v body="$4" '
    function box(height, depth, width) { return sprintf("%.0f %.0f %.0f", width, height, depth) }
    function name_it(size,    key, end, kind, ends) {
      key = line SUBSEP size
      if (!(key in left) || right_most[key] - left[key] > 32768) {
        kind = "UNCHECKED LINE"
        ends = "build.sh cannot tell where on the page it ends"
      } else {
        end = right_most[key] / 65536 + width + over
        if (end > paper) {
          kind = "CUT LINE"
          ends = sprintf("it ends %.1fpt past the right edge of the page", end - paper)
        } else if (end > paper - 18.07) {
          kind = "CUT LINE"
          ends = sprintf("it ends %.1fpt from the right edge of the page, where a printer cuts it off", paper - end)
        } else if (end > margin) {
          kind = "wide line"
          ends = sprintf("it ends %.1fpt into the right margin", end - margin)
        } else {
          kind = "wide line"
          ends = sprintf("it ends %.1fpt short of the right margin. Check that it covers nothing beside it", margin - end)
        }
      }
      if (kind != "wide line") bad = 1
      text = sprintf("%s in %s, %s of %s: %.1fpt too wide for its column, and %s.", kind, pdf, where, body, over, ends)
      if (!said[text]++) print text
      over = 0
    }
    FILENAME == ARGV[1] {
      if (/^Unit:/) unit = substr($0, 6)
      if (!/^\(/) next
      if (!unit) unit = 1
      split(substr($0, 2), f, /[,:]/)
      size = box(f[6] * unit, f[7] * unit, f[5] * unit)
      at = f[3] * unit
      split(f[2] SUBSEP size "\n" SUBSEP size, keys, "\n")
      for (i = 1; i <= 2; i++) {
        if (!(keys[i] in left) || at < left[keys[i]]) left[keys[i]] = at
        if (!(keys[i] in right_most) || at > right_most[keys[i]]) right_most[keys[i]] = at
      }
      synced = 1
      next
    }
    /^build\.sh page: / { paper = $3 + 0; margin = $4 + 0; next }
    /^build\.sh body read$/ { if (over) name_it(""); read = 1; next }
    paper && /^Overfull \\hbox \(/ {
      if (over) name_it("")
      over = substr($0, 17) + 0
      line = ""
      where = "the page header or footer"
      if (match($0, /lines? [0-9]+(--[0-9]+)?/)) {
        where = substr($0, RSTART, RLENGTH)
        line = where
        sub(/.*[ -]/, "", line)
        sub(read ? "--.*" : "--", read ? " to the end" : " to ", where)
      }
      next
    }
    over && /^\\hbox\(/ {
      split(substr($0, 7), n, /[+)x]+/)
      width = n[3] + 0
      name_it(box(n[1] * 65536, n[2] * 65536, n[3] * 65536))
    }
    END {
      if (over) name_it("")
      if (paper && synced) exit bad
      print "build.sh: the log or the SyncTeX data is missing, so the lines of " pdf " were not checked"
      exit 1
    }
  ' "$2" "$1"
}

fail=0
for name in "$@"; do
  for variant in paper key; do
    pdf="$name.pdf"
    [ "$variant" = key ] && pdf="$name-KEY.pdf"
    built="$work/.build-$$-$pdf"
    wrapped="$src/.build-$$-$pdf.tex"
    wrapper "$name" "$variant" >"$wrapped"
    (cd "$src" && tectonic --chatter minimal --keep-logs --synctex --outdir "$work" "${wrapped##*/}") >"$built.out" 2>&1
    status=$?
    rm -f "$wrapped"
    if [ "$status" -ne 0 ]; then
      echo "FAILED: $name ($variant)" >&2
      grep -m 8 -E '^!|error' "$built.out" >&2
      fail=1
      continue
    fi
    gzip -dc "$built.synctex.gz" >"$built.synctex" 2>/dev/null
    if name_wide_lines "$built.log" "$built.synctex" "$pdf" "$name-body.tex" >"$built.lines"; then
      cat "$built.lines"
      mv "$built.pdf" "$out/$pdf"
      echo "built $out/$pdf"
    else
      cat "$built.lines" >&2
      echo "FAILED: $name ($variant): $pdf was not written. Rewrite each CUT LINE and UNCHECKED LINE so it fits its column: put words in text, not in \\text{} or \\mbox{}, split a long display with \\\\, and shorten the cell or widen its column in a table." >&2
      fail=1
    fi
  done
done
exit "$fail"
