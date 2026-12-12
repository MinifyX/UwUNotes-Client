; Cisco IOS colouring. Capture names are the ones gpui-component's themes know.
; gpui-component keeps the first capture of a span, so specific patterns come
; before general ones.

(comment) @comment

; An indented ` !` is a separator too.
(command . (word) @comment (#eq? @comment "!"))

; Lines that close a block.
(command . (word) @keyword
  (#any-of? @keyword "exit" "end" "exit-address-family"))

; `description …` is free text.
(command . (word) @property (#eq? @property "description"))

; A section header names what follows: `interface Gi0/1`, `router bgp 65000`.
(section . (command . (word) @title))
(section1 . (command . (word) @title))
(section2 . (command . (word) @title))

(negation) @keyword

; Otherwise the first word of a line is the command: `ip`, `switchport`, …
(command . (word) @function)

((word) @keyword
  (#any-of? @keyword
    "permit" "deny" "remark" "any" "host" "eq" "neq" "gt" "lt" "range" "log"
    "in" "out" "shutdown" "enable" "disable" "default" "match" "set"
    "route-map" "prefix-list" "access-group" "access-class" "standby" "vrrp"
    "track" "mode" "trunk" "access" "native" "allowed" "encapsulation" "dot1q"
    "secret" "password" "username" "privilege" "transport" "login" "local"
    "ssh" "telnet" "none"))

; Encrypted or hashed secrets stand out, so nobody pastes one by accident.
((word) @string.special
  (#match? @string.special "^\\$[0-9a-z]+\\$"))

(ipv4) @number
(ipv6) @number
(mac) @number
(number) @number
(interface) @type
(string) @string
