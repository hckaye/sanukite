// Local-only kit. Record seconds for unassisted success and x for failure.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const platforms = ['Windows', 'macOS', 'Linux', 'iOS', 'Android']
const order = [['S/A', 'O/B'], ['O/A', 'S/B'], ['S/B', 'O/A'], ['O/B', 'S/A'], ['S/A', 'O/B']]
const people = order.map((_, i) => 'P' + (i + 1))
const topics = [
  ['A', '海辺', '白い灯台の裏手', '防波堤', '日傘', '貝殻'],
  ['B', '高原', '小さな風車の裏', '展望台', '雨具', '木の実']
]
const tasks = ['追記', '新規', '検索', 'リンク']
const roster = ['参加者', '先', '後', '選好', '接続', '圏外', '両版', '消失', '誤完了']
const header = os => [os, ...people.flatMap(id => [id + '-S', id + '-O']), '比較可']
const schedule = i => [people[i], ...order[i]]
const check = (ok, message) => { if (!ok) throw Error(message) }

function init(dir, os) {
  check(platforms.includes(os), '対象 OS を指定してください')
  mkdirSync(dir) // Never write into an existing study or Vault.
  const save = (file, text) => writeFileSync(join(dir, file), text + '\n', { flag: 'wx' })
  const sheet = [header(os), ...tasks.map(t => [t, ...Array(11).fill('')]),
    roster, ...people.map((_, i) => [...schedule(i), ...Array(6).fill('')])]
  save('sheet.tsv', '\uFEFF' + sheet.map(row => row.join('\t')).join('\n'))
  for (const [kit, place, phrase, spot, gear, find] of topics) {
    // Both apps see identical files and duplicate titles. Only the prompts vary.
    for (const [vault] of topics) {
      const root = join(vault, place)
      mkdirSync(join(dir, root), { recursive: true })
      save(join(root, '旅程.md'), '# ' + place + 'の旅程\n\n朝の予定を確認する。\n\n午後は自由行動。')
      save(join(root, '散策.md'), '# 散策\n\n' + phrase + 'で午前九時に休憩する。\n\n' + find + 'を探す。')
      save(join(root, '集合.md'), '---\naliases: [' + place + 'の集合場所]\n---\n# 集合\n\n' + spot + 'の入口で待ち合わせ。')
    }
    save('課題' + kit + '.md', [
      '1. 直前のノートを開き、末尾に「' + place + 'へは朝八時に出発。」と一行追記して、保存を確かめてください。',
      '2. 新しいメモを作り、「' + gear + 'を用意する」というチェックリストを一件書いてください。',
      '3. 本文に「' + phrase + '」があるノートを探し、その段落の「午前九時」を「午前十時」に変え、元の場所に戻ってください。',
      '4. 今の段落から、' + place + 'の「集合」ノートにリンクしてください。リンク先を開き、元の段落に戻ってください。'
    ].join('\n\n'))
  }
  console.log(os + ' 用の空の記録票と課題を作成しました。')
}

function milliseconds(cell) {
  if (cell === 'x') return null
  const ms = Math.round(Number(cell) * 1000)
  check(/^\d+(\.\d{1,3})?$/.test(cell) && ms > 0 && Number.isSafeInteger(ms * 200), '成功時の秒数か x が必要です')
  return ms
}
function bit(cell) {
  check(cell === '0' || cell === '1', '0 または 1 を記入してください')
  return Number(cell)
}
function median(values) {
  values.sort((a, b) => a - b)
  const n = values.length
  return (values[(n - 1) >> 1] + values[n >> 1]) / 2
}

function score(dir) {
  const rows = readFileSync(join(dir, 'sheet.tsv'), 'utf8').replace(/^\uFEFF/, '').trimEnd()
    .split(/\r?\n/).map(row => row.split('\t').map(s => s.trim()))
  const os = rows[0][0]
  check(platforms.includes(os) && rows.length === 11, 'OS または記録票の行数を確認してください')
  function row(index, prefix, count = 0) {
    const cells = rows[index]
    const end = prefix.length + count
    check(prefix.every((v, i) => cells[i] === v) && cells.slice(end).every(c => !c),
      (index + 1) + ' 行目の見出し・順序・列数が違います')
    const data = cells.slice(prefix.length, end)
    check(data.length === count && data.every(Boolean), (index + 1) + ' 行目に未記入の欄があります')
    return data
  }
  row(0, header(os))
  row(5, roster)
  let fast = 0, review = false, failed = false
  const report = tasks.map((name, i) => {
    const data = row(i + 1, [name], 11)
    const comparable = bit(data.pop())
    const times = data.map(milliseconds)
    const pairs = people.map((_, j) => times.slice(j * 2, j * 2 + 2))
    const [s, o] = [0, 1].map(k => pairs.filter(p => p[k] !== null).length)
    const both = pairs.filter(p => !p.includes(null))
    const label = name + '　成功 S ' + s + '/5、O ' + o + '/5　両方 ' + both.length + ' 人'
    if (s < 4 || s < o) failed = true
    if (!comparable || !both.length) {
      review = true
      return label + '　比較を再確認'
    }
    const [a, b] = [0, 1].map(k => median(both.map(p => p[k])))
    const faster = 100 * a <= 85 * b, slower = 100 * a > 105 * b
    if (faster) fast++
    if (slower) failed = true
    const gate = faster ? '15%以上短縮' : slower ? '5%超の遅延' : '許容範囲'
    return label + '　中央値 S ' + a / 1000 + ' 秒、O ' + b / 1000 + ' 秒　短縮率 ' +
      ((1 - a / b) * 100).toFixed(2) + '%（' + gate + '）'
  })
  let preferred = 0, synced = 0, lost = 0, falseDone = 0
  people.forEach((_, i) => {
    const [choice, ...flags] = row(i + 6, schedule(i), 6)
    check(['S', 'O', '-'].includes(choice), '選好は S、O、- のいずれかです')
    const [connect, offline, recover, loss, wrong] = flags.map(bit)
    if (choice === 'S') preferred++
    if (connect && offline && recover) synced++
    lost += loss
    falseDone += wrong
  })
  console.log(os, ...report.map(s => '\n' + s))
  console.log('15%以上短縮 ' + fast + '/4　S 選好 ' + preferred + '/5　同期全項目 ' + synced + '/5')
  console.log('原稿消失 ' + lost + ' 人　誤完了表示 ' + falseDone + ' 人')
  const syncFailed = synced < 4 || lost > 0 || falseDone > 0
  const status = syncFailed || failed || preferred < 4 ? 1 : review ? 2 : fast < 2 ? 1 : 0
  console.log('比較・同期課題の判定　' + ['合格', '不合格', '再判定が必要'][status])
  process.exitCode = status
}

try {
  const [op, dir, os] = process.argv.slice(2)
  if (op === 'init' && dir && process.argv.length === 5) init(dir, os)
  else if (op === 'score' && dir && process.argv.length === 4) score(dir)
  else throw Error('node scripts/ux-study.mjs init DIR OS  または  score DIR')
} catch (error) {
  console.error('判定保留　' + (error.code ? 'ファイルと保存先を確認してください' : error.message))
  process.exitCode = 2
}
