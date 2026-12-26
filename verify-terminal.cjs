// Run the terminal used by Koala in memory. No DOM, shell or profile.
const { Terminal } = require('@xterm/xterm');
require('./terminal-widths.cjs');
const inputs = {
  emoji: 'hello🙂🙂\r\n🌟',
  'emoji margin': '1234567🙂X',
  'emoji insert': 'abcd\r\x1b[4h👍🏻Z',
  'emoji overwrite': '12345678\x1b[?7l🙂🌟',
  'emoji and CJK': '⚡東京🙂漢Ａ!',
  'emoji repeat': '😀\x1b[3b',
  'emoji presentation': '❤️a✈️b',
  'family sequence': '👨‍👩‍👧‍👦Z',
  flags: '🇨🇦🇯🇵1️⃣#️⃣',
  'mixed private symbols': '\ue000🙂\u{f0000}\u{20000}x',
  'emoji alternate': '🔍\x1b[?1049h⭐\x1b[?1049l🚲',
  'emoji tab': '🙂\x1bH\r\t❄️',
  'hard reset': '\x1b[20hbefore\x1bcabc\ndef',
  'tab at wrap': '12345678\tA',
  'tab backwards': 'abcdefgh\x1b[Zx',
  'wide insert wrap': 'abcde\r\nABCD\x1b[H\x1b[8G\x1b[4h東',
  lastcol: 'a\r\nb\r\nc\r\nd\x1b[?7l\x1b[8Gabc',
  'lastcol+ins': 'a\r\nb\r\nc\r\nd\x1b[?7l\x1b[8G\x1b[4habc',
  'clear tabs': '\x1b[3g12345\x1bH\r\tX\x1b[!p\r\tZ',
  'insert and move': 'abc\x1b[4h\x1b[2DZ\x1b[!pQ',
  'tabs after swap':
    '\x1b[?1049h\x1b[H\x1b[3g123\x1bH\x1b[?1049l\x1b[?1049h\x1b[H\tQ',
  'alt 47': 'a\x1b[?47hB\x1b[?47lC',
  'alt 1047': 'a\x1b[?1047hB\x1b[?1047lC',
  'alt 1049': 'a\x1b[?1049hB\x1b[?1049lC',
  'repeat wide': 'あ\x1b[2b',
  'repeat combining': 'a\u0301\x1b[2b',
  'margin toggle': '\x1b[?7l1234567890\x1b[?7hA\x1b[4h\x1b[!pB',
  'wide insert': 'abcd\r\x1b[4h東X\x1b[4l!',
  'wide margin': '\x1b[?7l1234567東京',
  'graphics set': '\x1b)0\x0elqqk\r\nx\x0f東京\x0ex\r\nmqqj\x0fq',
  'tab stops': '\x1b[3g\x1b[4G\x1bH\x1b[7G\x1bH\r\tA\x1b[IB\x1b[2Z\x1b[g\r\t',
  'soft reset':
    '\x1b[3gABC\x1bH\x1b[?1;2004h\x1b[?25l\x1b[20h\x1b[31m\x1b(0\x1b[!pq\nx\r\t',
  'new lines': '\x1b[20hfirst\nsecond\nthird',
  restore: 'one\x1b7\x1b[3;3Htwo\x1b8!',
  index: 'one\x1bDtwo\x1bEthree',
  'reverse index': 'first\x1b[H\x1bMsecond',
  overwrite: 'loading\r\x1b[Kdone',
  'clear display': 'hello\r\nthere\x1b[2J\x1b[Hready',
  'scroll region': 'top\x1b[2;3r\x1b[2Hone\r\ntwo\r\nthree',
  alternate: 'main\x1b[?1049h\x1b[HALT\x1b[?1049l!',
  'editor flags': '\x1b[?1;2004h\x1b[?1049h\x1b[Hmain',
  repeat: '\x1b(0q\x1b[3b\x1b(B\x1b[2;2fB\x1b[2aC\x1b[eD',
  'line edits': 'abcdef\r\x1b[2C\x1b[2P\x1b[2@xy',
  Unicode: 'a\u0301b東京é\r\nГород',
  'wrapped text': 'abcd1234xyz',
  'carriage return': '12345678\rA',
};
async function compare() {
  const result = [];
  for (const [name, input] of Object.entries(inputs)) {
    const terminal = new Terminal({
      cols: 8,
      rows: 4,
      scrollback: 2000,
      screenReaderMode: true,
      cursorBlink: true,
    });
    await new Promise((resolve) => terminal.write(input, resolve));
    const b = terminal.buffer.active;
    const rows = Array.from({ length: 4 }, (_, i) =>
      b.getLine(i).translateToString(true),
    );
    result.push({
      name,
      input,
      expected: {
        rows,
        cursor: [b.cursorY, b.cursorX],
        alternate: b.type === 'alternate',
        paste: terminal.modes.bracketedPasteMode,
        application: terminal.modes.applicationCursorKeysMode,
      },
    });
    terminal.dispose();
  }
  process.stdout.write(JSON.stringify(result));
}
compare().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
