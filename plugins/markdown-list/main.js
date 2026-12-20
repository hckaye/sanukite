function markdownList({ selection }) {
  return {
    replacement: selection.replace(/^([ \t]*)・[ \t　]*/gmu, "$1- ")
  };
}
