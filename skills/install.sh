#!/bin/bash
# sparsehive skill 설치 스크립트
# Claude Code 글로벌 커맨드로 설치한다.
#
# 사용법:
#   ./skills/install.sh
#   # 또는
#   bash skills/install.sh

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SKILL_SRC="$SCRIPT_DIR/sparsehive.md"
DEST_DIR="$HOME/.claude/commands"
DEST="$DEST_DIR/sparsehive.md"

if [ ! -f "$SKILL_SRC" ]; then
    echo "오류: $SKILL_SRC 파일을 찾을 수 없습니다." >&2
    exit 1
fi

mkdir -p "$DEST_DIR"

if [ -f "$DEST" ]; then
    echo "기존 파일 덮어쓰기: $DEST"
fi

cp "$SKILL_SRC" "$DEST"
echo "설치 완료: $DEST"
echo "Claude Code에서 /sparsehive 로 사용할 수 있습니다."
