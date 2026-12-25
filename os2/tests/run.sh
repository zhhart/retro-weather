#!/bin/sh
# Builds for Linux and runs all tests. Needs gcc, python3 and openssl.
cd "$(dirname "$0")/.."
sh build.sh linux || exit 1
bin=$(pwd)/build/linux
tmp=$(mktemp -d)
servers=
trap 'kill $servers 2>/dev/null; rm -rf "$tmp"' EXIT
bad=0

expect() {      # what, text to find, command...
    what=$1 want=$2
    shift 2
    if "$@" 2>&1 | grep -qF -- "$want"; then
        echo "ok    $what"
    else
        echo "FAIL  $what: \"$want\" not found in:"
        "$@" 2>&1 | head -20
        bad=1
    fi
}

weather() {     # port, options...
    port=$1
    shift
    HTTPS_PROXY=http://127.0.0.1:$port WEATHER_DIR=$tmp "$bin/weather" "$@"
}

"$bin/test" "$tmp/test.ini" || bad=1

port=${PORT:-8950}
first=$port
for scene in storm snow calm broken limit empty; do
    python3 tests/fake.py "$tmp/ca" $port $scene > "$tmp/$scene.log" 2>&1 &
    servers="$servers $!"
    # One at a time: the first one makes the certificates.
    n=0
    until grep -q ready "$tmp/$scene.log" || [ $n -gt 50 ]; do sleep 0.2; n=$((n + 1)); done
    port=$((port + 1))
done

expect "untrusted server" "could not be trusted" weather $first Denver
export WEATHER_CA_FILE=$tmp/ca/ca.pem
expect "forecast" "Partly cloudy" weather $first Denver
expect "state after a comma" "Paris, Texas" weather $first "Paris, Texas"
expect "metric" "km/h" weather $first Denver -u metric
expect "alert text" "Palmer Divide" weather $first Denver --alerts
expect "unknown place" 'No place called "nowhere"' weather $first nowhere
expect "last place" "Denver, Colorado" weather $first
expect "snow" "Snow" weather $((first + 1))
expect "no alerts" "No active alerts" weather $((first + 2)) --alerts
expect "broken reply" "could not be read" weather $((first + 3))
expect "too many requests" "too many requests" weather $((first + 4))
expect "cut off" "cut off" weather $((first + 5))
expect "no connection" "Could not connect" weather 1

pids=
for i in 0 1 2 3 4; do
    HTTPS_PROXY=http://127.0.0.1:$((first + i)) "$bin/shot" "$tmp/r$i.ini" 960 600 type:Denver \
        key:9 job key:9 job random:$((i + ${SEED:-0})) \
        job random:$((i + ${SEED:-0} + 50)) > "$tmp/r$i.log" 2>&1 &
    pids="$pids $!"
done
for p in $pids; do wait "$p" || bad=1; done
if [ $bad = 0 ]; then echo "ok    random input"; else head -30 "$tmp"/r*.log; fi
exit $bad
