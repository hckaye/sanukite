#!/bin/sh
# Make the invented Vault that the pictures of every client show.
# Usage: vault.sh <folder>
set -eu
here=$(cd "$(dirname "$0")" && pwd)
vault=$1
mkdir -p "$vault/プロジェクト" "$vault/資料" "$vault/日誌" "$vault/添付"
cp "$here/beach.png" "$vault/添付/浜辺.png"
cp "$here/fieldwork.md" "$vault/プロジェクト/海辺のフィールドワーク.md"
cat > "$vault/プロジェクト/企画.md" <<'NOTE'
# 企画

[[海辺のフィールドワーク]]の続きを、1月の大潮に行う。

- 集合は5時
- [[観察日誌]]を持っていく
NOTE
cat > "$vault/観察日誌.md" <<'NOTE'
# 観察日誌

12月31日。[[海辺のフィールドワーク]]で見たことを書く。

海辺のフィールドワークは寒かった。
NOTE
printf '# 週の予定\n\n- [ ] 調査の準備\n- [x] 用紙の印刷\n' > "$vault/週の予定.md"
printf '# 用語集\n\n**潮だまり** 岩のくぼみに海水が残ったところ。 #海\n' > "$vault/資料/用語集.md"
printf '# 文献リスト\n\n1. 海岸の生き物\n2. 足跡の見分け方\n' > "$vault/資料/文献リスト.md"
long='A long English title that does not fit into a narrow sidebar'
printf '# %s\n\nPlain text with **bold**, *italic* and a [web link](https://example.com).\n' "$long" > "$vault/資料/$long.md"
for day in 01 02 03 04 05 06 07 08 09 10 11 12; do
    printf '# 12月%s日\n\n晴れ。風は北。\n' "$day" > "$vault/日誌/2026-12-$day.md"
done
