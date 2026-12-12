/**
 * Cisco IOS / IOS-XE / NX-OS configurations: `show running-config` output,
 * saved `.ios` files, the config a switch was set up from.
 *
 * A stream mode and not a Lezer grammar: an IOS config has no nesting worth
 * parsing — a mode line (`interface …`, `router …`) and the indented lines
 * below it — so colouring line by line is all there is, and it keeps the
 * module small. `detectCiscoIos` decides when a file without a telling name is
 * one, so `router.cfg`, `sw01.txt` and a pasted note get it too.
 */

import { StreamLanguage, type StreamParser } from '@codemirror/language';

/** First words that open or set something. */
const COMMANDS = new Set(
  (
    'aaa access-list address-family authentication banner boot bridge-domain cdp channel-group ' +
    'class class-map clock control-plane crypto default description dot1x enable encapsulation ' +
    'end exit exit-address-family hostname interface ip ipv6 key line lldp logging mac ' +
    'monitor mtu neighbor network no ntp object-group passive-interface password policy-map ' +
    'port-channel privilege redistribute rmon route-map router service service-policy shutdown ' +
    'snmp-server spanning-tree speed duplex standby switchport tacacs-server radius-server ' +
    'transport username version vlan vrf vtp wccp feature license archive errdisable ' +
    'track event action stopbits login exec-timeout access-class session-timeout'
  ).split(' '),
);

/** Words that are values rather than commands: states, actions, modes. */
const ATOMS = new Set(
  (
    'permit deny any host eq neq gt lt range established log log-input in out ' +
    'trunk access mode allowed native auto full half enable disable active passive on ' +
    'desirable none local secret md5 sha sha256 ssh telnet all input output both ' +
    'portfast bpduguard bpdufilter rapid-pvst pvst mst nonegotiate dynamic static'
  ).split(' '),
);

const INTERFACE =
  /^(?:(?:Ten|Forty|Hundred|TwentyFive)?Gig(?:abit)?Ethernet|FastEthernet|Ethernet|Serial|Loopback|Tunnel|Vlan|Port-channel|Management|mgmt|BDI|Dialer|Virtual-Template|Te|Gi|Fa|Fo|Hu|Twe|Eth|Et|Lo|Po|Tu|Vl|Se)\d+(?:\/\d+)*(?:\.\d+)?(?:-\d+)?/i;
const IPV4 = /^\d{1,3}(?:\.\d{1,3}){3}(?:\/\d{1,2})?/;
const IPV6 = /^(?=[0-9a-f:]*:[0-9a-f:]*:)[0-9a-f]{0,4}(?::[0-9a-f]{0,4}){2,7}(?:\/\d{1,3})?/i;
const MAC = /^[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}/i;

type State = {
  /** The character that ends an open `banner … ^C` block, or null. */
  bannerEnd: string | null;
  /** The rest of the line is free text (`description`, `remark`). */
  freeText: boolean;
};

export const ciscoIosParser: StreamParser<State> = {
  name: 'cisco-ios',
  startState: () => ({ bannerEnd: null, freeText: false }),
  copyState: (state) => ({ ...state }),

  token(stream, state) {
    if (stream.sol()) state.freeText = false;

    if (state.bannerEnd) {
      // The banner text runs until its delimiter, across lines.
      const end = state.bannerEnd;
      while (!stream.eol()) {
        if (stream.match(end)) {
          state.bannerEnd = null;
          return 'string';
        }
        stream.next();
      }
      return 'string';
    }

    if (state.freeText) {
      stream.skipToEnd();
      return 'string';
    }

    if (stream.eatSpace()) return null;

    // `!` opens a comment wherever it starts a word; IOS writes them alone on a line.
    if (stream.peek() === '!' || (stream.sol() && stream.peek() === '#')) {
      stream.skipToEnd();
      return 'comment';
    }

    if (stream.match(INTERFACE)) return 'typeName';
    if (stream.match(MAC)) return 'number';
    if (stream.match(IPV4)) return 'number';
    if (stream.match(IPV6)) return 'number';

    if (stream.match(/^"[^"]*"?/)) return 'string';

    const word = stream.match(/^[A-Za-z][\w-]*/) as RegExpMatchArray | null;
    if (word) {
      const text = word[0].toLowerCase();
      const first = stream.string.slice(0, stream.start).trim() === '';
      if (first && text === 'banner') {
        // `banner motd ^C` — the delimiter is the first character of the next word.
        const rest = stream.string.slice(stream.pos).match(/^\s+\S+\s+(\S)/);
        if (rest) {
          stream.match(/^\s+\S+\s+/);
          const delimiter = stream.string.slice(stream.pos).startsWith('^C')
            ? '^C'
            : (rest[1] ?? '');
          stream.pos += delimiter.length;
          state.bannerEnd = delimiter;
        }
        return 'keyword';
      }
      if (text === 'description' || text === 'remark' || text === 'alias') {
        state.freeText = true;
        return 'keyword';
      }
      if (first && (COMMANDS.has(text) || text === 'no')) return 'keyword';
      if (COMMANDS.has(text) && stream.string.slice(0, stream.start).trim() === 'no')
        return 'keyword';
      if (ATOMS.has(text)) return 'atom';
      return null;
    }

    if (stream.match(/^\d+/)) return 'number';
    stream.next();
    return null;
  },

  languageData: { commentTokens: { line: '!' } },
};

export const ciscoIos = StreamLanguage.define(ciscoIosParser);

/** Only the start is looked at; a guess must stay cheap. */
const SCAN_CHARS = 16_000;

const SIGNS: RegExp[] = [
  /^hostname \S+$/,
  /^interface \S+/,
  /^ ?(?:ip address|switchport|shutdown|no shutdown|description )/,
  /^router (?:ospf|bgp|eigrp|rip|isis)\b/,
  /^line (?:con|vty|aux)\b/,
  /^(?:ip|ipv6) route /,
  /^(?:ip )?access-list /,
  /^version \d+\.\d+$/,
  /^(?:enable secret|service (?:timestamps|password-encryption))\b/,
  /^vlan \d+/,
  /^spanning-tree /,
  /^end$/,
];

/**
 * `true` when the text reads like an IOS config. Takes three different signs
 * and at least one `hostname` or `interface` line: a note that only says
 * `end` and `vlan 10` is not a router.
 */
export function detectCiscoIos(text: string): boolean {
  const seen = new Set<number>();
  let anchor = false;
  let bangs = 0;
  for (const line of text.slice(0, SCAN_CHARS).split('\n')) {
    const trimmed = line.replace(/\r$/, '');
    if (trimmed === '!') {
      bangs += 1;
      continue;
    }
    SIGNS.forEach((sign, index) => {
      if (!seen.has(index) && sign.test(trimmed)) {
        seen.add(index);
        if (index <= 1) anchor = true;
      }
    });
  }
  return anchor && seen.size + (bangs >= 2 ? 1 : 0) >= 3;
}
