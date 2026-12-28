#!/bin/sh
# 게시할 파일을 하나씩 고른다: collect.sh <받은 폴더> <모을 폴더> <몇 번째 실행>
# 받은 폴더에는 빌드마다 폴더가 하나 있다(macos-x64, macos-x64-spare, ...). 없으면 여분을 쓴다.
# Store에 올릴 묶음(microsoft-store)은 서명이 없어 직접 깔 수 없으므로 고르지 않는다.
set -eu
from=$1
to=$2
# 여분은 서버가 배정되지 않았을 때만 쓴다. 시험이 실패한 것을 여분으로 덮지 않는다.
failed=$(cat "$from/failed-$3"-*/failed.txt 2>/dev/null | tr '\n' ' ')
if [ -n "$failed" ]; then
    echo "::error title=빌드나 시험이 실패했습니다::$failed"
    exit 1
fi
mkdir -p "$to"
missing=
for name in windows-x64 linux-x64 macos-arm64 macos-x64; do
    found=
    for dir in "$from/$name" "$from/$name-spare"; do
        for file in "$dir"/beanlens-v*-"$name".*; do
            [ -f "$file" ] || continue
            cp "$file" "$to/"
            found=$dir
        done
        [ -z "$found" ] || break
    done
    case $found in
        "") missing="$missing $name" ;;
        *-spare) echo "::notice title=$name::서버가 배정되지 않아 여분으로 만든 파일을 씁니다" ;;
    esac
done
if [ -n "$missing" ]; then
    echo "::error title=만들지 못한 파일:$missing::GitHub가 서버를 배정하지 못했습니다. 이 화면의 Re-run failed jobs를 누르면 이어서 게시합니다."
    exit 1
fi
ls -l "$to"
