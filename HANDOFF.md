# Sanukite 開発引き継ぎ

2026-12-21　公式 Sync の QR ログイン、自前 Server の認証設定を追加した。**一般配布・公式同期の販売は保留**。最初の動作確認にはコピーした Vault を使う。

[操作と画面](README.md) ｜ [実装計画](PLAN.md) ｜ [試験結果と測定条件](docs/verification.md) ｜ [合格条件](docs/clients.md) ｜ [CI](docs/ci.md)

## 直近の変更

- 認証追加後の [PC](https://github.com/hckaye/sanukite/actions/runs/50649783376) と [モバイル・Mac](https://github.com/hckaye/sanukite/actions/runs/50649783435) は CI 実行中。手元では Windows 版を再発行し、Linux の Release 版と双方向 TLS 同期を再確認した。公式 Worker はブラウザ・QR に相当する 2 組の模擬トークンで同一アカウントの契約を共有し、別アカウントと区別する試験が通った。

- [自前 Server](docs/server-run.md#登録方法を選ぶ) は初回 QR のみ。`--auth qr,pin,oidc --oidc-config ./oidc.json` で併用、`--auth pin` で PIN のみにできる。DB v2 に設定を保持する。変更時は未使用の招待を無効にする。登録済み端末は個別に失効する。自前 OIDC は管理端末でログインし、UserInfo の `sub` を Vault ごとに照合して招待を発行する方式。
- [公式 Sync](docs/official-sync-run.md#公式アカウントとqrログイン) は認証基盤のブラウザログインと QR を併用できる。5 OS に QR 表示・承認待ちと自前 PIN 欄を追加。Windows の Rust 試験 34 件で PIN・登録方法の制限・Vault 別許可・認証基盤の模擬応答などが通過。Google と Apple は認証基盤への登録が必要。実アカウント、カメラ、UI のキャンセルは未検証。
- [直前の PC 3 OS](https://github.com/hckaye/sanukite/actions/runs/50648285792) が全件合格。[Apple の再実行](https://github.com/hckaye/sanukite/actions/runs/50647023521) はシミュレータの 9 件中 8 件が合格。長文のリンク下線が別のブロックの太字より先に描画された。短いノートと同じく下線を最後に適用するよう修正した。認証変更後の各 OS の CI を確認する。

- [Windows CI](https://github.com/hckaye/sanukite/actions/runs/50647023593/job/156279833295) で通常版と Native AOT 版の操作試験が通った。Windows と Debian の CLI を同じ Server に接続し、初回確認、双方向の転送、競合時の両版保持、失効後の拒否も確認した。再現は [Linux の手順](docs/linux.md) を参照。
- [Vault 内の HTML アプリ](docs/vault-apps.md) を P7 に追加した。現段階は設計のみ。通常の起動・Markdown 編集に WebView を導入しない。HTML・JS・CSS は既存の添付許可リストに含めず、WebView に汎用ブリッジを直接渡さない。将来は HTML を表示モードで開き、ソース切替、個別の実行許可と同一 Vault 内のノートへの版付き変更提案を扱う。
- [公式 Sync の 2 回目](https://github.com/hckaye/sanukite/actions/runs/50646269489) は合格。pnpm で esbuild と workerd のインストール時スクリプトを無効にし、ロックファイル内の OS 別バイナリを使用した。Windows の空ディレクトリと Ubuntu の CI でテストと dry-run が通った。
- [Android と Apple の初回](https://github.com/hckaye/sanukite/actions/runs/50645399259) で Android の arm64・x86_64 ライブラリ、単体テスト、デバッグ APK・端末テスト用 APK が通った。Apple では Rust ライブラリの生成後に Swift の型検査が失敗した。拡張実行時の選択範囲の再確認を明示的に `@MainActor` にした。
- [PC の初回](https://github.com/hckaye/sanukite/actions/runs/50645399222) で 3 OS の Rust テスト、Windows の通常版、AI と外部拡張の試験が通った。Native AOT はリンク後、一覧表示で失敗。C#/WinRT がコレクションの受け渡しに必要なコードを生成する設定を有効にし、生成物に `List<Row>`、`Row[]` と `string[]` が含まれることを確認した。
- Ubuntu で 1 MiB の日本語ノートを開くと GTK のバイト位置エラーで終了した。装飾の境界を論理行に変更し、GTK 4.14 では記号を透明にして幅を縮める方法に切り替えた。Ubuntu CI と Debian 仮想環境で編集・Undo・保存が通った。

## 次の作業順

1. **[CI の再実行結果](https://github.com/hckaye/sanukite/actions) を確認する。** Apple の Xcode ビルドとシミュレータ試験、Ubuntu の長文操作、Native AOT の実機評価を優先する。通常の push では Android の端末試験は走らない。必要に応じて「Android and Apple clients」を手動実行し、`emulator` をオンにする。ホスト上の代替試験と実機試験の記録は分ける。
2. **Windows のメモリと長文表示を改善する。** 1 万件の索引更新後にアプリ単独で 161.0 MB、目標は関連プロセス合計 100 MB 以下。[追加測定](docs/measurements/windows-memory.json)で空の Vault でも 144.6 MB。件数によらない部分の優先度が高い。CI で 1 万件の通常版 122.7 MB に対し Native AOT は 96.4 MB。実機での再評価を優先する。約 1 MiB の本文を開く処理は約 2 秒。編集中の UTF-16 位置、改行、Undo、変更の競合を壊さずに改善し、同じ計測スクリプトで比較する。
3. **実際の画面と実機で操作を試す。** Windows の非表示起動は中央値 478 ms、p95 533 ms。表示と日本語 IME を含む性能は未判定。Linux は実機の Wayland、キーリング、外部拡張の隔離、および分割編集時に一度出た GTK の警告を確認する。モバイルは外部フォルダーの権限失効と再接続、オフライン編集、中断復帰、競合時の下書き保持を優先する。速度と [Obsidian 利用者による操作比較](docs/ux-study.md) は両方とも必須。
4. **異なる OS で同じ Server に接続する。** 試験用 LAN で Windows・Linux から始め、iOS・Android を加える。端末ごとに招待を再発行し、確認前の転送 0 件、承認後の本文と添付、切断中の同時編集、再接続、競合コピー、失効を照合する。PC 1 台内の OS 間試験は通過。実ネットワークと物理端末は未確認。
5. **外部サービスと配布条件を確認する。** 下記の登録、実課金環境の試験、運用費の確定、配布前レビューが済むまで販売を有効化しない。審査、アプリの公開、公式サービスのデプロイは行っていない。

## 手元で再開する

リポジトリ直下で実行する。各 SDK、生成したバインディング、`dist/`、テスト用の認証情報は Git に含めていない。ビルド環境は [Windows](docs/windows.md)、[Linux](docs/linux.md)、[Android・Apple](docs/mobile-build.md) を参照する。

```sh
cargo test --workspace --locked --all-targets
cargo build --locked --release -p sanukite-server
```

Windows では PowerShell 7.4 以降から次を実行する。

```powershell
./scripts/build-windows.ps1
./dist/windows-x64/desktop/Sanukite.Desktop.exe
./scripts/measure-windows.ps1 > windows-local.json
```

計測は使い捨ての Vault と新規プロセス 20 回を使う。比較用に [今回の生データ](docs/measurements/windows-runtime.json) を残した。Linux は [ビルドと仮想環境の手順](docs/linux.md) に従う。公式同期は Node.js 24 と pnpm で `services/sync` に移動し、`pnpm install --frozen-lockfile`、`pnpm test`、`pnpm run check` の順で試す。最後のコマンドは dry-run。

## 実装の所在と確認範囲

| 範囲 | 入口と確認状況 |
| --- | --- |
| Vault と同期 | [共通コア](crates/core)、[通信](crates/transport)、[単体 Server](crates/server)。Rust は 34 件合格。[起動・復元手順](docs/server-run.md)。自前 Server の管理者は本文を読める。 |
| ネイティブ UI | [Windows](apps/windows) は WinUI で 44 項目、[Linux](apps/linux) は Debian 12 の QEMU・Xvfb で編集と同期を確認。[Android](apps/android) はホスト JVM 18 件と DLL 経由の 4 件に加えて CI で APK ビルド済み。[Apple](apps/apple) は Xcode での修正を検証中。 |
| 外部同期 | [接続コード](crates/providers) と [登録手順](docs/providers.md)。GitHub・Dropbox・OneDrive・Google Drive・Box は実アカウント未検証。Box は認可中継が必要。iCloud は OS のフォルダー連携が使える環境に限る。 |
| AI と拡張 | PC は AI 専用パネルで Codex・Claude Code・Gemini CLI を選ぶ。3 種の代替 CLI で 2 往復を確認。実アカウントでの許可、停止、送信は未検証。[外部 MCP](docs/clients.md) と [JavaScript 拡張](docs/plugins.md)。Windows は 2 種の外部拡張と権限取り消しを確認。 |
| 公式 Sync と広告削除 | [サービス](services/sync) はローカル 23 件と dry-run が通り、その後に公式アカウントの照合試験を 1 件追加。モバイルの広告削除は買い切り、同期は任意のサブスク。[課金設定](docs/billing-setup.md)、[運用・販売判定](docs/official-sync-run.md)、[収支試算表](docs/Sanukite-Sync.xlsx)。0 人・少人数を含む実費と保守時間が未確定で、全人数での黒字は未証明。 |
| 権利と配布 | [LICENSE](LICENSE) に適用範囲を記載。共通コア・PC・Server は Apache-2.0。モバイル固有コードは [ストア配布許可制の案](LICENSE-MOBILE)。権利者、損害請求の条件、依存物、プライバシー表示、署名、審査は [配布方針](docs/distribution.md) に沿って確認する。 |
