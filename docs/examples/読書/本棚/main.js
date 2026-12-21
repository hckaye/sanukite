'use strict';
// 読書記録の「- [ ] 書名」を未読のカードにして並べる。「読了」を押すと、その行のチェックだけを
// 書き換えた全文を提案する。保存するのは Sanukite の確認画面で承認したときに限られる。

const shelf = document.getElementById('shelf');
const done = document.getElementById('done');
const notice = document.getElementById('status');
const choose = document.getElementById('choose');
const task = /^\s*[-*+]\s+\[([ xX])\]\s+(.*?)\r?$/;
const unchecked = /^(\s*[-*+]\s+\[) (\])/;

// 選んだノートと、最後に読んだ原文。提案は 1 件ずつ出す。
let note = null;
let waiting = null;

function books(text) {
  return text.split('\n').flatMap((line, index) => {
    const found = task.exec(line);
    return found ? [{ index, title: found[2].trim(), read: found[1] !== ' ' }] : [];
  });
}

function say(text) {
  notice.textContent = text;
}

function render() {
  const all = note ? books(note.text) : [];
  shelf.replaceChildren(...all.filter(book => !book.read).map(book => {
    const card = document.createElement('li');
    card.className = 'book';
    const title = document.createElement('span');
    title.className = 'title';
    title.textContent = book.title;
    const button = document.createElement('button');
    button.type = 'button';
    if (waiting && waiting.index === book.index) {
      card.classList.add('waiting');
      button.textContent = '確認待ち';
    } else {
      button.textContent = '読了';
    }
    button.disabled = waiting !== null;
    button.addEventListener('click', () => finish(book));
    card.append(title, button);
    return card;
  }));
  done.replaceChildren(...all.filter(book => book.read).map(book => {
    const item = document.createElement('li');
    item.textContent = book.title;
    return item;
  }));
  document.documentElement.dataset.books = String(all.length);
}

async function load() {
  const page = await sanukite.readNote(note.id);
  note.text = page.text;
  note.version = page.version;
  render();
}

async function show(picked) {
  note = { id: picked.id, name: picked.name, text: '', version: '' };
  waiting = null;
  try {
    await load();
    say(`「${note.name}」を表示しています。`);
  } catch (error) {
    note = null;
    render();
    say(error.message);
  }
}

async function finish(book) {
  if (!note || waiting) return;
  const lines = note.text.split('\n');
  // 行のほかの部分と改行は 1 文字も変えない。
  lines[book.index] = lines[book.index].replace(unchecked, '$1x$2');
  waiting = { index: book.index, proposal: '' };
  render();
  try {
    const made = await sanukite.proposeEdit(note.id, note.version, lines.join('\n'));
    waiting.proposal = made.proposalId;
    say(`「${book.title}」を読了にする変更を提案しました。確認画面で承認すると保存されます。`);
  } catch (error) {
    // ノートが別の場所で書き換わっていた場合など。最新の内容を読み直す。
    waiting = null;
    say(error.message);
    await load().catch(() => {});
  }
}

sanukite.onEvent(event => {
  if (event.event === 'note') {
    show(event);
  } else if (waiting && event.proposalId === waiting.proposal) {
    waiting = null;
    if (event.event === 'saved') {
      say('保存しました。');
      load().catch(error => say(error.message));
    } else {
      say('提案は却下されました。ノートは変更していません。');
      render();
    }
  }
});

choose.hidden = false;
choose.addEventListener('click', () => {
  sanukite.pickNote().then(show, error => say(error.message));
});
say('「ノートを選ぶ」で読書記録を選んでください。');
document.documentElement.dataset.ready = '1';
