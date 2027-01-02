#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
out=.cache/typing-perf
app=dist/小秋拼音输入法.app/Contents
name=${1:?请指定基准二进制名称}
tag=${2:?请指定新的日志名}
[[ "$name" =~ ^[A-Za-z0-9_-]+$ && "$tag" =~ ^[A-Za-z0-9_-]+$ ]] || exit 2
[[ -x "$out/bin/$name" ]] || { echo "请先运行 tools/perf/build.sh $name" >&2; exit 2; }
[[ -s "$app/Resources/dict.bin" && -s "$app/Info.plist" ]] || { echo "请先运行 scripts/build.sh" >&2; exit 2; }

cache=${7:-${MallocLargeCache:-app}}
if [[ "$cache" == app ]]; then
    cache=$(plutil -extract LSEnvironment.MallocLargeCache raw -o - "$app/Info.plist" 2>/dev/null) || cache=default
fi
case "$cache" in
    0|1|default) ;;
    *) echo "MallocLargeCache 只接受 app、default、0 或 1" >&2; exit 2 ;;
esac

log="$out/logs/$tag"
mkdir -p "$out/logs"
mkdir "$log"
printf '%s\n' "$cache" > "$log/MallocLargeCache"
if [ -n "${XIAOQIU_BENCH_INDEX:-}" ]; then
    shasum -a 256 < "$XIAOQIU_BENCH_INDEX" > "$log/index.sha256"
fi
if [ -n "${XIAOQIU_BENCH_HEAD:-}" ]; then
    shasum -a 256 < "$XIAOQIU_BENCH_HEAD" > "$log/head.sha256"
fi
cp "$out/bin/$name.sha256" "$log/source.sha256"
(cd "$app/Resources"; find model -type f -print | LC_ALL=C sort | while IFS= read -r f; do
    shasum -a 256 "$f"
done; shasum -a 256 dict.bin) > "$log/resources.sha256"
profile=$(mktemp -d "$out/profile.XXXXXX")
trap 'rm -rf "$profile"' EXIT
"$out/monitor" "$log/memory.csv" "$cache" "$out/bin/$name" "$app/Resources" "$profile" \
    "${3:-1}" "${4:-55}" "${5:-full}" "${6:-1000}" > "$log/events.jsonl"
python3 -B tools/perf/compare.py "$tag" | tee "$log/summary.txt"
