/**
 * Cisco IOS / IOS-XE / NX-OS running configs.
 *
 * A config is lines; a line indented by one more space than the one above
 * belongs to it (`interface Gi0/1` → ` ip address …`). That nesting becomes
 * `section` nodes, which is what the editor folds. Three levels are enough for
 * IOS (`router bgp` → ` address-family` → `  network`); anything deeper is
 * flattened into the third.
 *
 * Words are not classified here: keywords like `permit` or `shutdown` are
 * picked out by the highlight query, so a new keyword is a query change, not
 * a grammar change. Only shapes the eye cares about get their own token:
 * addresses, numbers, interface names, quoted strings.
 *
 * Regenerate src/ with `tree-sitter generate` (see ../../README.md).
 */
const NL = /\r?\n/;

module.exports = grammar({
  name: 'cisco',

  // Spacing is meaningful at the start of a line, so nothing is skipped.
  extras: () => [],

  rules: {
    config: ($) => repeat($._top),

    _top: ($) => choice($.section, $.command, $.comment, $._blank),

    _blank: () => token(prec(-1, seq(/[ \t]*/, NL))),

    // Only at the start of a line: an indented ` !` is read as a command and
    // coloured by the query.
    comment: () => token(seq(/![^\r\n]*/, NL)),

    section: ($) => prec.right(seq(alias($._line0, $.command), repeat1($._in1))),
    _in1: ($) => choice($.section1, alias($._line1, $.command)),
    section1: ($) => prec.right(seq(alias($._line1, $.command), repeat1($._in2))),
    _in2: ($) => choice($.section2, alias($._line2, $.command)),
    section2: ($) => prec.right(seq(alias($._line2, $.command), repeat1(alias($._line3, $.command)))),

    command: ($) => $._line0,
    _line0: ($) => seq($._content, NL),
    _line1: ($) => seq($._i1, $._content, NL),
    _line2: ($) => seq($._i2, $._content, NL),
    _line3: ($) => seq($._i3, $._content, NL),

    _i1: () => ' ',
    _i2: () => '  ',
    _i3: () => /   +/,

    _content: ($) => seq(
      optional($.negation),
      $._token,
      repeat(seq($._space, $._token)),
      optional($._space),
    ),
    _space: () => /[ \t]+/,

    negation: () => token(prec(3, seq('no', /[ \t]+/))),

    // No precedence on these: the longest match wins, so `100M` or a hash
    // like `0822455D0A16` stays one word. On a tie (`10`, `Gi0/1`) the token
    // listed first here wins over `word`.
    _token: ($) => choice(
      $.ipv4,
      $.ipv6,
      $.mac,
      $.number,
      $.interface,
      $.string,
      $.word,
    ),

    ipv4: () => /\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}(\/\d{1,2})?/,
    ipv6: () => /[0-9A-Fa-f]{0,4}(:[0-9A-Fa-f]{0,4}){2,7}(\/\d{1,3})?/,
    mac: () => /[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}/,
    number: () => /\d+/,
    interface: () => token(seq(
      /([Gg]igabit|[Ff]ast|[Tt]en[Gg]igabit|[Tt]wenty[Ff]ive[Gg]ig[Ee]|[Hh]undred[Gg]ig[Ee]|[Ff]orty[Gg]igabit)?[Ee]thernet|[Gg]i|[Ff]a|[Tt]e|[Ee]th?|[Ll]oopback|[Ll]o|[Vv]lan|[Vv]l|[Pp]ort-channel|[Pp]o|[Tt]unnel|[Tt]u|[Ss]erial|[Ss]e|[Mm]gmt/,
      /\d+(\/\d+)*(\.\d+)?/,
    )),
    string: () => token(seq('"', /[^"\r\n]*/, '"')),
    word: () => /[^ \t\r\n]+/,
  },
});
