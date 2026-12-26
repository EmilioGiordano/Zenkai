#!/usr/bin/env bash
# Opens the app on a macOS runner with real keys and leaves a picture of each step.
# Usage: macos-ui.sh <folder of the app> <folder for the pictures>
set -uo pipefail
app=$1 shots=$2
mkdir -p "$shots"
cp fixtures/compat/chart.xlsx "$shots/book.xlsx"
cp "$shots/book.xlsx" "$shots/before.xlsx"
shot() { screencapture -x "$shots/$1.png"; }
keys() { osascript -e 'tell application "System Events" to tell (first process whose name is "zenkai") to set frontmost to true' -e "tell application \"System Events\" to $1"; sleep 1; }

"$app/zenkai" "$PWD/$shots/book.xlsx" > "$shots/app.log" 2>&1 &
pid=$!
sleep 15
shot 1-open
keys 'key code 119 using command down' # Cmd+End
keys 'key code 125'
keys 'keystroke "typed on a mac"'
keys 'key code 36'
keys 'keystroke "=6*7"'
keys 'key code 36'
shot 2-typed
keys 'keystroke "z" using command down'
shot 3-undo
keys 'keystroke "y" using command down'
shot 4-redo
keys 'keystroke "s" using command down'
sleep 2
shot 5-saved
keys 'keystroke "p" using {control down, shift down}'
shot 6-palette
keys 'key code 53'
keys 'key code 126' # Up, to the formula
keys 'keystroke "c" using command down'
keys 'key code 124'
keys 'key code 124'
keys 'keystroke "v" using command down'
keys 'keystroke "b" using command down'
shot 6b-pasted
keys 'keystroke "f" using command down'
shot 6c-find
keys 'key code 53'
keys 'keystroke "s" using {command down, shift down}'
sleep 2
shot 7-save-as
keys 'keystroke "copy"'
keys 'key code 36'
sleep 2
shot 7b-saved-as
keys 'keystroke "last"'
keys 'key code 36'
keys 'keystroke "w" using control down'
sleep 1
shot 7c-close-with-changes
keys 'key code 53'
if ! kill -0 "$pid"; then
  echo "the app ended early" >&2
  exit 1
fi
kill "$pid"
sleep 1
"$app/zenkai" "$PWD/$shots/book.xlsx" >> "$shots/app.log" 2>&1 &
pid=$!
sleep 10
shot 8-reopened
kill "$pid"
cp -R "$HOME/Library/Application Support/Zenkai" "$shots/profile" 2>/dev/null
if cmp "$shots/before.xlsx" "$shots/book.xlsx"; then
  echo "the save wrote nothing" >&2
  exit 1
fi
for book in book copy; do
  unzip -p "$shots/$book.xlsx" 'xl/sharedStrings.xml' 'xl/worksheets/*.xml' | grep -q "typed on a mac" || {
    echo "$book.xlsx lacks the typed text" >&2
    exit 1
  }
done
