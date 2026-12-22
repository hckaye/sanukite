# Sanukite プラグインの言語選定と SDK v1

[計画](../PLAN.md) ｜ [クライアントと変更承認](clients.md) ｜ [保存と同期](sync.md)

**プラグイン言語は JavaScript の 1 言語とする。** UTF-8 の `main.js` を [QuickJS-NG](https://quickjs-ng.github.io/quickjs/) で実行する。スクリプトが処理結果を返し、Rust が権限と変更の適用を管理し、各 OS が UI を描画する。WebView、ブラウザ、Node.js は使わない。選択範囲の変換と、読み取り専用の一覧表示を実装している。

## 1. 選定理由

画面を持つ個人用ツールは [Vault 内の HTML アプリ](vault-apps.md) として扱う。言語は同じ JavaScript だが、HTML アプリは WebView で動き、実行環境、API、許可はコマンド SDK と別になっている。

Sanukite で最初に作る拡張は、選択した文章の整形と、その結果を一覧や差分で見せるコマンド。作者が一般に普及した言語で日本語の文章を手軽に扱えること、利用者に追加インストールを求めずに済むこと、4 環境で実行を制御できることを重視した。

| 言語と実行系 | 作者にとっての利点 | 組み込みと運用の判断 |
| --- | --- | --- |
| **JavaScript / QuickJS-NG** | [Unicode に対応した正規表現](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Regular_expressions/Unicode_character_class_escape)、置換、JSON が標準。Obsidian 向けの純粋な文章処理を持ち込みやすい。 | Rust からメモリと中断を制御できる。モバイルでの検証範囲は限定的で、実機試作を優先する。 |
| [Lua](https://www.lua.org/manual/5.5/manual.html#6.5) / [mlua](https://github.com/mlua-rs/mlua) | 小さなコマンドを短く書け、Rust への組み込みにも向く。 | 標準の文字列はバイト単位で、UTF-8 ライブラリの対象は符号化処理。Unicode の文字種を使った加工には補助機能が要る。 |
| [Ruby / mruby](https://mruby.org/) | ブロックや列挙で行ごとの加工を表現しやすい。 | 標準 Ruby との機能差があり、正規表現などに使える [mrbgems](https://github.com/mruby/mruby/blob/master/doc/guides/mrbgems.md) の選定と各環境での保守が必要。 |
| [Python / CPython](https://docs.python.org/3/extending/embedding.html) | Unicode 文字列、標準の正規表現、文章処理ライブラリが充実。 | [iOS への組み込み](https://docs.python.org/3/using/ios.html) ではインタープリターと標準ライブラリの同梱、バイナリ拡張の配布方法を管理する負担がある。 |
| [Rhai](https://rhai.rs/book/) | Rust と直接連携でき、ホストから [操作回数を制限](https://rhai.rs/book/safety/max-operations.html) できる。 | Rust 側の導入は容易。既存のプラグイン作者には固有の構文や標準機能を覚える負担がある。 |

決め手は、標準の文字列処理で初期の用途を満たせることと、既存の作者が参加しやすいこと。[Obsidian の公式サンプル](https://github.com/obsidianmd/obsidian-sample-plugin) は TypeScript から JavaScript を生成する。文字列を受け取って返す処理は移植しやすい。Obsidian の API、DOM、Node.js に依存した部分は書き換えが必要で、既存プラグインをそのまま読み込むことはできない。

アプリの通常起動時にはエンジンを初期化しない。コアでの実測値と、外部プロセスを含む試験の範囲を[検証記録](verification.md)に示した。

## 2. 作者が用意する 2 ファイル

選択した文章の行頭にある「・」を Markdown の箇条書きに変える例。PC では Vault 外のディレクトリを選び、権限を確認して導入する。ビルド工程は不要。

**`plugin.toml`** にコマンドと必要な権限を記載する。

```toml
id = "example.markdown-list"
version = "1.0.0"
api_version = 1
permissions = ["selection.read", "selection.propose"]

[[commands]]
id = "markdownList"
title = "中黒の箇条書きを Markdown に変換"
```

**`main.js`** にコマンド ID と同名の関数を書く。

```js
function markdownList({ selection }) {
  return {
    replacement: selection.replace(/^([ \t]*)・[ \t　]*/gmu, "$1- ")
  };
}
```

「・ 会議メモ」と「・資料を送る」の 2 行を選んで実行すると、「- 会議メモ」と「- 資料を送る」への置換を提案する。行頭の字下げと本文中の「設計・開発」はそのまま残る。

### 読み取り専用の一覧

[未完了タスクのサンプル](../plugins/task-list/)は `selection.read` のみを使う。選択した Markdown を独立した文章として解析し、チェック欄のある行の番号を `taskLines` で渡す。行番号は選択の先頭が 1。コードフェンスを含めて選択すれば、その中の例はタスクに数えない。外側の文章やファイル名は渡さない。

一般の一覧も同じ形式で作れる。たとえば次の関数を `main.js` に書き、マニフェストの `commands` で `id = "countLines"`、トップレベルで `permissions = ["selection.read"]` を指定する。

```js
function countLines({ selection }) {
  const count = selection.split("\\n").filter(line => line.trim()).length;
  return { items: [{ title: count + " 行", description: "空行を除いた選択範囲" }] };
}
```

`items` は空の配列から最大 100 件まで。各項目の `title` は必須で UTF-8 の 1,024 バイト以内、任意の `description` は 4,096 バイト以内。どちらも OS 標準のテキストとして表示する。HTML やファイル操作は扱わない。上限超過、未知の項目、変更と一覧を同時に返す結果は拒否する。読み取り専用の権限で `replacement` を返しても変更は提案できない。一覧は閉じれば消え、提案や承認履歴には残らない。

## 3. 実行と承認

1. **導入**　ホストはマニフェストを読み、ID、API 版、権限、パッケージ内の固定ファイル `main.js` を確認する。コマンド一覧の表示にコード実行は不要。利用者が対象 Vault と権限を確認し、コードの変更や権限追加があれば再確認する。
2. **入力**　初期権限は空とする。例では `selection.read` で選択文字列だけを渡す。選択が空なら無効にし、IME 変換中は確定か取消を待つ。対象ノート、版、選択範囲はホストで保持する。
3. **結果**　`selection.propose` が許可されたコマンドから置換文字列を受け取る。JavaScript の文字位置は UTF-16、共通コアは UTF-8 のため、プラグインに原文上の位置を計算させない。不正な文字列、過大な出力、対象ファイルの指定は拒否する。
4. **適用**　ホストは権限と版を再確認し、[AI と共用する差分確認](clients.md) に渡す。版が変わった場合は再実行を促す。承認後は、反映した版のままであれば承認履歴から取り消せる。拒否、中断、エラー時は原稿と同期キューを変更しない。

Windows の配布用ビルドは `scripts/test-plugins.ps1` で 2 つのサンプルを外部拡張として実行し、権限の取り消し、承認前の原稿の保持を確認する。アプリ、CLI と `sanukite-plugin` は同じ版で使う。

`sanukite isolation` は、拡張も Vault も使わない小さなコマンドを隔離したプロセスで 1 回実行し、成功すれば「拡張を隔離して実行できます。」と表示する。失敗したときは、隔離に使う OS の仕組みが出したメッセージと終了の状態を表示する。Linux は bubblewrap、macOS は sandbox-exec を使う。Ubuntu 24.04 では [AppArmor のプロファイル](linux.md#ubuntu-2404-の-apparmor-プロファイル)を先に入れる。macOS の隔離は、CI の macOS 26.7.3 と macOS 15.8.3（それぞれ arm64 と x86_64）で成功を確認した。それまではワーカーが起動時に終了していた（[原因と修正](verification.md#macos-26-での外部拡張の隔離)）。macOS 14 では実行していない。

## 4. 実行環境と制限

- **Rust との接続**　[rquickjs](https://github.com/DelSkayn/rquickjs) 経由で QuickJS-NG を組み込む。必要な言語機能だけを有効にし、ファイル、ネットワーク、シェル、認証情報、ネイティブモジュールの読み込みを公開しない。外部からはソースだけを受け付け、[コンパイル済みバイトコードは受け付けない](https://quickjs-ng.github.io/quickjs/developer-guide/intro/)。配布時は依存版を固定し、ライセンスと著作権表示を含める。
- **実行制限**　[rquickjs の Runtime](https://docs.rs/rquickjs/latest/rquickjs/struct.Runtime.html) でメモリ・スタックの上限と中断処理を設定する。エンジンのメモリ上限が効かないカスタムアロケーターは使わない。ホストは入出力サイズと実行時間も制限する。
- **PC 直接配布版**　外部拡張は OS の権限を絞った別プロセスで実行する。応答がなければ対象プロセスを停止する。隔離できない環境では外部コードを実行しない。すべての外部拡張を無効にして起動できるようにする。
- **モバイルストア版**　初版では審査対象のアプリに同梱したコマンドのみを UI スレッド外で実行する。外部スクリプトの配布可否は [Apple 2.5.2・4.7](https://developer.apple.com/app-store/review/guidelines/) と [Google Play の実行コード規定](https://support.google.com/googleplay/android-developer/answer/16559646?hl=en) に照らし、配布先ごとに判断する。JavaScript の採用だけでは承認を見込めない。

## 5. 実装時の判定

[QuickJS-NG の対応表](https://quickjs-ng.github.io/quickjs/supported_platforms/) では iOS と Android のテスト範囲が限られる。[rquickjs のビルド要件](https://docs.rs/rquickjs/latest/rquickjs/#bindings) に従って、対象ごとのバインディング生成を最初の試作に含める。

| 段階 | 確認する結果 |
| --- | --- |
| P0 | Windows、Linux、iPhone、Android で同じ例を実行する。日本語、絵文字、CRLF を含む入力の変換結果を比較し、初回実行時の遅延とメモリ増分を測る。 |
| P1〜P3 | PC で外部コマンド、スマホで同梱コマンドを使う。権限の取消、実行中の版変更、時間超過で原稿が変わらないことを確認する。 |
| P4〜P5 | SDK v1、サンプル、一覧パネルを公開し、macOS と iPad へ展開する。各配布先で導入可能な拡張の範囲を明記する。 |
