#!/usr/bin/env bash
# The Windows app's UI tests in a Parallels VM of their own: run in the Windows in use they take its
# foreground. No window, no sound; the VM goes back to its clean snapshot before each run.
#
#   apps/windows/test-vm.sh                everything, and clippy as CI runs it
#   apps/windows/test-vm.sh a_test_name    what a test's name holds, as `cargo test` filters
#
# This Mac's working tree, uncommitted changes and all, is built in the main Windows VM ($BUILD_VM),
# in a checkout of its own (C:\Users\elijah\lumenna-ui-tests), and what is built is run in the test
# VM, which holds no tools and is the only one this ever stops or takes back to a snapshot.
# `prlctl exec --current-user` runs it on the signed-in desktop: a program started over SSH has
# none, and UI Automation would find no windows. The checkout, or worktree, has to be in the home
# folder, which is what the main VM sees of this Mac.
set -euo pipefail
cd "$(dirname "$0")/../.."
build_vm=${BUILD_VM:-Windows 11}
test_vm="Lumenna Windows Tests"
snapshot=clean
# The program itself: the one on the path is a shell script around it, which now and then takes a minute.
prlctl='/Applications/Parallels Desktop.app/Contents/MacOS/prlctl'
guest='C:\Users\elijah\lumenna-ui-tests'
work=target/windows-vm
case $PWD in "$HOME"/*) ;; *) echo "error: $PWD is not in the home folder, which is all the VM sees" >&2; exit 1 ;; esac
payload=$PWD/$work/payload
filter=${1:-}
case $filter in *[!A-Za-z0-9_:]*) echo "error: a test's name is letters, digits and _" >&2; exit 1 ;; esac

# One run at a time, from any checkout: they share the VMs, the build's folder and the ref.
exec 9> "${TMPDIR:-/tmp}/lumenna-windows-vm.lock"
lockf -s -t 0 9 || { echo "error: another run has the test VM" >&2; exit 1; }

# Runs a script in a VM, what it says going to a log. Parallels now and then refuses to run anything
# (PrlJob_…: Invalid argument) and takes the same a moment later: tried again only where the script
# never said it started. And now and then it never returns though the script has ended, so a script
# says last that it finished, and with what, which is gone by.
guest_run() {
  local vm=$1 log=$2 status running finished
  shift 2
  for _ in 1 2 3 4 5; do
    status=0
    # Emptied here and not by the command beside this, or the run before's last line could be read as its own.
    : > "$log"
    "$prlctl" exec "$vm" --current-user "$@" >> "$log" 2>&1 &
    running=$!
    while kill -0 "$running" 2> /dev/null; do
      finished=$(tr -d '\r' < "$log" | sed -n 's/^finished \([0-9-]*\)$/\1/p')
      if [ -n "$finished" ]; then
        sleep 2
        kill "$running" 2> /dev/null || true
        wait "$running" 2> /dev/null || true
        return "$((finished != 0))"
      fi
      sleep 1
    done
    wait "$running" || status=$?
    grep -q '^started' "$log" && return "$status"
    grep -q '^PrlJob_' "$log" || return "$status"
    sleep 5
  done
  return "$status"
}

# What git sees here, as a commit on no branch, for the VM to fetch from the shared home folder.
index=$(mktemp -u)
cp "$(git rev-parse --git-path index)" "$index"
GIT_INDEX_FILE=$index git add -A
tree=$(GIT_INDEX_FILE=$index git write-tree)
rm -f "$index"
git update-ref refs/lumenna/windows-vm "$(git commit-tree "$tree" -p HEAD -m 'The working tree, for the Windows VM')"

rm -rf "$payload"
mkdir -p "$payload"
shared='\\Mac\Home'${PWD#"$HOME"}
shared=${shared//\//\\}
# The repository itself: a worktree's own .git names it by a path the VM does not have.
from='//Mac/Home'$(cd "$(git rev-parse --git-common-dir)" && pwd | sed "s|^$HOME||")
# A whole run is held to what CI is, which nothing on a Mac can say of this app.
lint='rem'
[ -n "$filter" ] || lint='cargo clippy -q -p lumenna-windows --all-targets -- -D warnings || exit /b 1'
sed 's/$/\r/' > "$work/build.cmd" <<EOF
@echo off
echo started
call :build
echo finished %errorlevel%
exit /b %errorlevel%
:build
setlocal
rem ring's C is built by Visual Studio's ARM64 clang.
for /d %%d in ("C:\\Program Files\\Microsoft Visual Studio\\*") do for /d %%e in ("%%d\\*") do if exist "%%e\\VC\\Tools\\Llvm\\ARM64\\bin\\clang.exe" set "PATH=%%e\\VC\\Tools\\Llvm\\ARM64\\bin;%PATH%"
if not exist $guest\\.git git init -q $guest || exit /b 1
cd /d $guest || exit /b 1
git -c safe.directory=* fetch -q --no-tags --depth 1 "$from" refs/lumenna/windows-vm || exit /b 1
git -c core.longpaths=true checkout -q -f --detach FETCH_HEAD || exit /b 1
cargo build -q -p lumenna-cli --bin lum || exit /b 1
$lint
cargo test -p lumenna-windows --test ui --no-run --message-format=json-render-diagnostics > target\\ui-tests.json || exit /b 1
copy /y target\\ui-tests.json "$shared\\target\\windows-vm\\payload" > nul || exit /b 1
copy /y target\\debug\\lum.exe "$shared\\target\\windows-vm\\payload" > nul || exit /b 1
copy /y target\\debug\\lumenna.exe "$shared\\target\\windows-vm\\payload" > nul || exit /b 1
for /f "usebackq delims=" %%f in (\`powershell -NoProfile -Command "(Get-Content target\\ui-tests.json | ConvertFrom-Json | Where-Object { \$_.executable -and \$_.target.name -eq 'ui' }).executable"\`) do copy /y "%%f" "$shared\\target\\windows-vm\\payload\\ui.exe" > nul || exit /b 1
EOF
if ! guest_run "$build_vm" "$work/build.log" "$shared\\target\\windows-vm\\build.cmd"; then
  grep -A12 -E '^error' "$work/build.log" >&2 || tail -20 "$work/build.log" >&2
  exit 1
fi
[ -s "$payload/ui.exe" ] || { echo "error: the build left no ui.exe; see $work/build.log" >&2; exit 1; }

# In the test VM the two programs go where they were built: that path is compiled into the tests.
sed 's/$/\r/' > "$payload/run.cmd" <<EOF
@echo off
echo started
call :tests
echo finished %errorlevel%
exit /b %errorlevel%
:tests
mkdir $guest\\target\\debug 2> nul
copy /y %~dp0*.exe $guest\\target\\debug\\ > nul || exit /b 1
cd /d $guest
set RUST_BACKTRACE=1
target\\debug\\ui.exe --ignored --test-threads=1 $filter
EOF

id=$("$prlctl" snapshot-list "$test_vm" -j | python3 -c "
import json, sys
print(next((i for i, s in json.load(sys.stdin).items() if s['name'] == '$snapshot'), ''))")
[ -n "$id" ] || { echo "error: $test_vm has no snapshot named $snapshot" >&2; exit 1; }
stop() { "$prlctl" stop "$test_vm" --kill > /dev/null 2>&1 || true; }
trap stop EXIT
stop
"$prlctl" snapshot-switch "$test_vm" --id "$id" > /dev/null
"$prlctl" set "$test_vm" --shf-host-del payload > /dev/null 2>&1 || true
"$prlctl" set "$test_vm" --shf-host on > /dev/null
"$prlctl" set "$test_vm" --shf-host-add payload --path "$payload" --mode ro > /dev/null
"$prlctl" start "$test_vm" > /dev/null 2>&1 || true
ready=
for _ in $(seq 60); do
  if "$prlctl" exec "$test_vm" --current-user cmd /c 'dir \\Mac\payload\run.cmd' > /dev/null 2>&1; then ready=1; break; fi
  sleep 2
done
[ -n "$ready" ] || { echo "error: $test_vm did not come up signed in, with the shared folder" >&2; exit 1; }

status=0
guest_run "$test_vm" "$work/test.log" cmd /c '\\Mac\payload\run.cmd' || status=$?
tr -d '\r' < "$work/test.log" | grep -E '^test |panicked at|^test result|^error' || tail -20 "$work/test.log"
echo "log: $PWD/$work/test.log"
exit "$status"
