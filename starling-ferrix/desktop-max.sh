set -eu
export HOME=$(mktemp -d "$PWD/profile.XXXXXX")
export LD_LIBRARY_PATH=$PWD/desktop/usr/lib/x86_64-linux-gnu QT_PLUGIN_PATH=$PWD/desktop/usr/lib/x86_64-linux-gnu/qt5/plugins
# Mumble 1.5 stores its per-host certificate pin as the SHA1 digest of the DER leaf.
python3 - <<'PY'
import os,hashlib,ssl,sqlite3,pathlib
db=pathlib.Path.home()/'.local/share/Mumble/Mumble/mumble.sqlite'
db.parent.mkdir(parents=True,exist_ok=True)
cert=ssl.PEM_cert_to_DER_cert(pathlib.Path(os.environ['SSL_CERT_FILE']).read_text())
with sqlite3.connect(db) as con:
 con.execute('CREATE TABLE IF NOT EXISTS cert (id INTEGER PRIMARY KEY AUTOINCREMENT, hostname TEXT, port INTEGER, digest TEXT)')
 con.execute('CREATE UNIQUE INDEX IF NOT EXISTS cert_host_port ON cert(hostname,port)')
 con.execute("INSERT OR REPLACE INTO cert(hostname,port,digest) VALUES ('127.0.0.1',64739,?)",(hashlib.sha1(cert).hexdigest(),))
PY
export SSL_CERT_DIR="$HOME/ca"
mkdir -p "$SSL_CERT_DIR"
cp "$SSL_CERT_FILE" "$SSL_CERT_DIR/lab.pem"
openssl rehash "$SSL_CERT_DIR"
export XDG_RUNTIME_DIR="$HOME" PIPEWIRE_REMOTE=no-server
export PULSE_SERVER=unix:$HOME/no-pulse ALSA_CONFIG_PATH="$HOME/null.conf"
printf 'pcm.!default { type invalid }\n' > "$ALSA_CONFIG_PATH"
export DBUS_SESSION_BUS_ADDRESS=unix:path=$HOME/missing
export SPEECHD_ADDRESS=unix_socket:$HOME/missing
desktop/usr/bin/mumble -m -n 'mumble://Desktop@127.0.0.1:64739/?version=1.5.0' >desktop.log 2>&1 &
pid=$!
trap 'kill "$pid" || true' EXIT
sleep 1
if id=$(xdotool search --onlyvisible --name '^Audio Tuning Wizard$'|head -1);then
 if [ -n "$id" ];then xdotool windowfocus "$id" key Escape;fi
fi
sleep .6
id=$(xdotool search --onlyvisible --name '^Certificate Management$'|head -1)
if [ -n "$id" ];then xdotool windowfocus "$id" key Escape;fi
sleep 4
xdotool mousemove 75 419 click 1
xdotool type 'Hello Bob from Mumble'
xdotool key Return
sleep 1
import -window root screen.png
convert screen.png -crop 740x440+0+0 trim.png
sleep 2
