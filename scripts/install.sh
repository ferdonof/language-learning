#!/usr/bin/env bash
# Installs English Learning Agent into ONE self-contained directory.
# Shipped inside the release archive as install.sh; run it from the extracted folder.
#
# Usage: ./install.sh [--prefix DIR] [--with-audio] [--pull-model] [--help]
#   --prefix DIR   where everything goes (default: ~/english-agent)
#   --with-audio   install the speech engines (about 1 GB, needs `uv` and internet) and turn voice on
#   --pull-model   run `ollama pull` for the configured model if it is missing (needs internet)
#
# Layout under DIR:
#   bin/english-agent       launcher: points the app's config, data, state and cache at DIR, then runs it
#   libexec/english-agent   the real binary
#   config/ data/ state/ cache/   everything the app writes (database, backups, logs, speech engines)
#   vault/                  the Obsidian vault (open this folder in Obsidian)
#   docs/                   documentation
# Running it again upgrades the binary and keeps your config, database and vault.
set -euo pipefail

prefix="$HOME/english-agent"
with_audio=0
pull_model=0
die() { echo "error: $*" >&2; exit 1; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --prefix) [[ $# -ge 2 ]] || die "--prefix needs a directory"; prefix="$2"; shift 2 ;;
    --with-audio) with_audio=1; shift ;;
    --pull-model) pull_model=1; shift ;;
    -h|--help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option: $1 (try --help)" ;;
  esac
done

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[[ -x "$here/english-agent" ]] || die "run this script from the extracted release folder (english-agent binary not found next to it)"
[[ -f "$here/config.example.toml" ]] || die "config.example.toml not found next to the installer"

case "$prefix" in
  *\"*|*\|*|*\\*|*$'\n'*) die "the directory cannot contain quotes, pipes, backslashes or newlines" ;;
esac
mkdir -p "$prefix"
prefix=$(cd "$prefix" && pwd)

if ! "$here/english-agent" --version >/dev/null 2>&1; then
  die "the binary does not run on this machine (wrong architecture or missing system libraries)"
fi

echo "Installing into $prefix"
mkdir -p "$prefix"/{bin,libexec,docs,config,data,state,cache}

install -m755 "$here/english-agent" "$prefix/libexec/english-agent"
cp -f "$here"/README.md "$here"/LICENSE "$here"/THIRD-PARTY-LICENSES.md "$prefix/docs/" 2>/dev/null || true
[[ -d "$here/docs" ]] && cp -f "$here"/docs/*.md "$prefix/docs/"

cat > "$prefix/bin/english-agent" <<'LAUNCHER'
#!/usr/bin/env bash
# Runs the app with all of its files kept inside this installation directory.
root=$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." && pwd)
export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data"
export XDG_STATE_HOME="$root/state" XDG_CACHE_HOME="$root/cache"
exec "$root/libexec/english-agent" "$@"
LAUNCHER
chmod 755 "$prefix/bin/english-agent"
app="$prefix/bin/english-agent"

cfg="$prefix/config/english-agent/config.toml"
if [[ -e "$cfg" ]]; then
  echo "Keeping your existing configuration."
else
  mkdir -p "$(dirname "$cfg")"
  sed "s|^vault_path = .*|vault_path = \"$prefix/vault\"|" "$here/config.example.toml" > "$cfg"
fi

vault="$prefix/vault"
if [[ -d "$vault" && -n "$(ls -A "$vault")" ]]; then
  echo "Keeping your existing vault."
else
  "$app" memory init
fi

if [[ $with_audio -eq 1 ]]; then
  command -v uv >/dev/null || die "--with-audio needs \`uv\` (https://docs.astral.sh/uv/)"
  "$app" audio install
  sed -i 's/^enabled = false/enabled = true/' "$cfg"
fi

model=$(sed -n 's/^model = "\(.*\)".*/\1/p' "$cfg" | head -1)
if command -v ollama >/dev/null; then
  if ollama list 2>/dev/null | awk 'NR>1{print $1}' | grep -qx "$model"; then
    echo "Ollama model $model is installed."
  elif [[ $pull_model -eq 1 ]]; then
    ollama pull "$model"
  else
    echo "note: Ollama model $model is missing. Run: ollama pull $model   (or re-run with --pull-model)"
  fi
else
  echo "note: Ollama is not installed. Install it from https://ollama.com and run: ollama pull $model"
fi

echo
echo "Checking the installation:"
"$app" doctor || echo "doctor reported problems (see above); the files are installed anyway."

cat <<EOF

Installed. Start it with:
  $app
or add it to your PATH:
  export PATH="$prefix/bin:\$PATH"

Everything lives in $prefix: delete that folder to remove the app and its data.
The vault is $prefix/vault (open it in Obsidian). Moving the folder later needs memory.vault_path
updated in $cfg.
EOF
