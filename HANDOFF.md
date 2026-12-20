# Sanukite 開発引き継ぎ

2026-12-21　Windows と Linux の開発版を動かし、Windows から Debian への Server のバックアップ移行まで確認した時点。**一般配布・公式同期の販売は保留**。最初の動作確認にはコピーした Vault を使う。

[操作と画面](README.md) ｜ [実装計画](PLAN.md) ｜ [試験結果と測定条件](docs/verification.md) ｜ [合格条件](docs/clients.md) ｜ [CI](docs/ci.md)

## 直近の変更

- [初回 CI](https://github.com/hckaye/sanukite/actions/runs/50645399222) で macOS の Rust コア、CLI、Server のテストとビルドが通った。Swift アプリのビルドは別ジョブで確認する。
- [公式 Sync の初回 CI](https://github.com/hckaye/sanukite/actions/runs/50645399242) で pnpm が依存物のビルド許可の未設定を検出した。ロックファイル内の OS 別バイナリを使い、esbuild と workerd のインストール時スクリプトを明示的に無効化した。Windows の空ディレクトリから固定依存の導入、23 件のテストと dry-run を確認。Ubuntu の再実行結果を確認する。

## 次の作業順

1. **残りの [Actions](https://github.com/hckaye/sanukite/actions) を確認する。** ローカルで実行できなかった Xcode・Android SDK/NDK・Windows Native AOT のビルド結果を優先する。通常の push では Android の端末試験は走らない。必要に応じて「Android and Apple clients」を手動実行し、`emulator` をオンにする。ホスト上の代替試験と実機試験の記録は分ける。
2. **Windows のメモリと長文表示を改善する。** 1 万件の索引更新後にアプリ単独で 161.0 MB、目標は関連プロセス合計 100 MB 以下。まず空の Vault と 1 万件でプロファイルを比較する。約 1 MiB の本文を開く処理は約 2 秒。編集中の UTF-16 位置、改行、Undo、変更の競合を壊さずに改善し、同じ計測スクリプトで比較する。
3. **実際の画面と実機で操作を試す。** Windows の非表示起動は中央値 478 ms、p95 533 ms。表示と日本語 IME を含む性能は未判定。Linux は実機の Wayland、キーリング、外部拡張の隔離、および分割編集時に一度出た GTK の警告を確認する。モバイルは外部フォルダーの権限失効と再接続、オフライン編集、中断復帰、競合時の下書き保持を優先する。速度と [Obsidian 利用者による操作比較](docs/ux-study.md) は両方とも必須。
4. **異なる OS で同じ Server に接続する。** 試験用 LAN で Windows・Linux から始め、iOS・Android を加える。端末ごとに招待を再発行し、確認前の転送 0 件、承認後の本文と添付、切断中の同時編集、再接続、競合コピー、失効を照合する。今回確認したのは OS ごとのループバック TLS と、Windows のバックアップを Debian に復元してノート・PNG が一致するところまで。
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
| Vault と同期 | [共通コア](crates/core)、[通信](crates/transport)、[単体 Server](crates/server)。Rust は 31 件合格。[起動・復元手順](docs/server-run.md)。自前 Server の管理者は本文を読める。 |
| ネイティブ UI | [Windows](apps/windows) は WinUI で 44 項目、[Linux](apps/linux) は Debian 12 の QEMU・Xvfb で編集と同期を確認。[Android](apps/android) はホスト JVM 18 件と DLL 経由の 4 件、[Apple](apps/apple) は Swift 構文検査まで。 |
| 外部同期 | [接続コード](crates/providers) と [登録手順](docs/providers.md)。GitHub・Dropbox・OneDrive・Google Drive・Box は実アカウント未検証。Box は認可中継が必要。iCloud は OS のフォルダー連携が使える環境に限る。 |
| AI と拡張 | PC は AI 専用パネルで Codex・Claude Code・Gemini CLI を選ぶ。3 種の代替 CLI で 2 往復を確認。実アカウントでの許可、停止、送信は未検証。[外部 MCP](docs/clients.md) と [JavaScript 拡張](docs/plugins.md)。Windows は 2 種の外部拡張と権限取り消しを確認。 |
| 公式 Sync と広告削除 | [サービス](services/sync) はローカル 23 件と dry-run を確認。モバイルの広告削除は買い切り、同期は任意のサブスク。[課金設定](docs/billing-setup.md)、[運用・販売判定](docs/official-sync-run.md)、[収支試算表](docs/Sanukite-Sync.xlsx)。0 人・少人数を含む実費と保守時間が未確定で、全人数での黒字は未証明。 |
| 権利と配布 | [LICENSE](LICENSE) に適用範囲を記載。共通コア・PC・Server は Apache-2.0。モバイル固有コードは [ストア配布許可制の案](LICENSE-MOBILE)。権利者、損害請求の条件、依存物、プライバシー表示、署名、審査は [配布方針](docs/distribution.md) に沿って確認する。 |
