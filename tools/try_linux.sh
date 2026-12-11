#!/bin/bash
# Opens the finished AppImage on a pretend screen with both panels out, and checks that all three windows
# are there and drawn. Leaves a picture and the app's log in check/.
set -u
app=$1
mkdir -p check/data
chmod +x "$app"
python3 - <<'PY'
import json, sqlite3
db = sqlite3.connect("check/data/homescar.db")
db.execute("CREATE TABLE saved (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
places = {"shell": [100, 150], "panels": {"library": {"open": True}, "queue": {"open": True}}}
db.execute("INSERT INTO saved VALUES ('app', ?)", (json.dumps({"volume": 0.0, "places": places}),))
db.commit()
PY
export DISPLAY=:97 APPIMAGE_EXTRACT_AND_RUN=1 HOMESCAR_DATA="$PWD/check/data"
Xvfb :97 -screen 0 1400x900x24 & screen=$!
sleep 2
"$app" > check/app.log 2>&1 & homescar=$!
sleep 25
import -window root check/screen.png
xwininfo -root -tree > check/windows.txt
alive=no; kill -0 $homescar 2>/dev/null && alive=yes
pkill -x homescar; kill $screen
rm -rf check/data
echo "still running: $alive"; cat check/app.log; grep -i homescar check/windows.txt
colours=$(identify -format %k check/screen.png)
echo "colours on the screen: $colours"
[ $alive = yes ] && [ "$(grep -c '"Homescar' check/windows.txt)" -ge 3 ] && [ "$colours" -gt 5000 ]
