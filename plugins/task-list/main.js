function taskList({ selection, taskLines }) {
  const lines = selection.split("\n");
  const items = [];
  for (const line of taskLines) {
    const marker = /\[([ xX])\](.*)/u.exec(lines[line - 1]);
    if (!marker || marker[1] !== " ") continue;
    if (items.length === 100) {
      items[99].description += "  ·  以降は選択範囲を絞ってください";
      break;
    }
    const title = marker[2].trim() || "（無題）";
    items.push({
      title: title.length > 240 ? Array.from(title).slice(0, 239).join("") + "…" : title,
      description: "選択範囲の " + line + " 行目"
    });
  }
  return { items };
}
