# diavolo-dialogue

Data model and YAML format for diavolo dialogue scripts.

```rust
use diavolo_dialogue::Dialogue;

let dialogue: Dialogue = "nodes:\n  main:\n  - message: Hello world\n".parse()?;
```

`Dialogue::from_yaml` (also `str::parse`) parses the text and then validates it (see [Validation](#validation)). A `Dialogue` is always valid: its fields are read through methods, and to change one, take it apart with `into_parts` and put it back with `Dialogue::from_parts`, which validates it again.

A dialogue with [`imports`](#imports) is read with `Dialogue::load`, which asks for the content of each file by its path: this crate reads no files itself.

```rust
let dialogue = Dialogue::load("dialogues/intro.dialogue.yml", |path| std::fs::read_to_string(path))?;
```

Its errors are `LoadDialogueError`s, which name the file. A host that has to read the files before, e.g. asynchronously, finds them with `imported_paths`. `Declarations` is a [declaration file](#declaration-files), and `all_events` of either lists the events a game has to handle.

A failed validation is `ParseDialogueError::Validation` with every contradiction found (`ValidationErrors`), each with its kind, its line (`main[2]`) and, when read from text, its line and column in the text. Deserializing through serde (`serde_yaml::from_str`) validates too, but reports the contradictions as a message only.

## File naming

Name dialogue files `<name>.dialogue.yml`, e.g. `intro.dialogue.yml`. The parser does not look at the file name, but this pattern lets editors pick the [JSON Schema](#json-schema) by file name, and bevy-diavolo loads only files with this extension.

Name [declaration files](#declaration-files) `<name>.dialogue.d.yml`, e.g. `game.dialogue.d.yml`. They have a schema of their own, and `*.dialogue.yml` does not match them.

## Example

### Hello world

```yaml
nodes:
  main:
  - message: Hello world
```

### Feature tour

A village shop that uses every line type and most options: types and params, node params, choices from a map, a list and an expression, a selection with quantities, a system message, a text the player types, events sent to the game, a wait, and `goto`, `call`, `return` and `exit` with templates and expressions.

<!-- allow-non-english: shows multilingual texts -->
```yaml
$schema: ./dialogue.schema.json
version: '0.0'
name: Village shop
actor:
  count: 2  # 0: the player, 1: the shopkeeper
types:
  Quest:
    id: string
    title: string
    reward: integer
    due?: integer
params:
  player_name: string
  quests: list<Quest>
  gold: mut integer
  inventory: mut map<integer>
  visits: mut integer
events:
  play_sound:
    params:
      sound: string
  fade_out: {}
nodes:
  main:
  - message: It was a quiet morning in the village.
  - owner: 1
    message:
      en: Welcome, ${player_name}! You have ${gold}G.
      ja: いらっしゃい、${player_name}さん！所持金は${gold}Gだね。
    options:
      face_tag: happy
      speed: 1.2
      font:
        weight: 700
        color: "#ffcc00"
        size: 28
      listeners: [0]
  - set: { visits: visits + 1 }
  - if: visits > 1
    owner: 1
    message:
      en: Back again? That makes ${visits} visits.
      ja: また来てくれたね。${visits}回目だ。
  - id: menu
    choice:
      buy: { en: Buy, ja: 買う }
      quest: { en: Quests, ja: 依頼 }
      leave: { en: Leave, ja: 立ち去る }
    options:
      message:
        owner: 1
        texts:
          en: What can I do for you?
          ja: 何にする？
      items:
        buy: { enabled: gold >= 10 }
        quest: { if: quests.length > 0 }
      default: leave
      timeout: 30
  - call: '${lines.menu.selected === "leave" ? "farewell" : lines.menu.selected}'
  - if: lines.menu.selected !== "leave"
    goto: menu
  - if: visits === 1
    id: nickname
    input:
      en: What shall I call you next time?
      ja: 次からはなんと呼べばいい？
    owner: 1
    options:
      initial: ${player_name}
      hint: { en: Up to 12 characters, ja: 12文字まで }
      max_length: 12
  - id: save
    confirm:
      en: Save the game?
      ja: セーブしますか？
    options:
      response:
        yes: { en: Save, ja: セーブする }
        no: { en: Don't save, ja: セーブしない }
      message:
        kind: system
  - exit: 'lines.save.approved ? 1 : 0'  # 1 asks the host to save

  buy:
    mutates: [gold, inventory]
    lines:
    - id: cart
      selection:
        potion: { en: Potion (50G), ja: ポーション (50G) }
        ether: { en: Ether (200G), ja: エーテル (200G) }
        herb: Herb (10G)
      options:
        message:
          owner: 1
          texts:
            en: How many would you like?
            ja: いくつ買う？
        quantity:
          max: 9
          items:
            ether: { max: 'Math.max(0, Math.min(3, Math.floor(gold / 200)))' }
          total: { max: 10 }
        initial: { potion: 1 }
        max: 2
        valid: 'gold >= 50 * (self.quantities.potion ?? 0) + 200 * (self.quantities.ether ?? 0) + 10 * (self.quantities.herb ?? 0)'
    - if: lines.cart.selected.length === 0
      return: false
    - id: paid
      call: pay
      args:
        amount: '50 * (lines.cart.quantities.potion ?? 0) + 200 * (lines.cart.quantities.ether ?? 0) + 10 * (lines.cart.quantities.herb ?? 0)'
    - set:
        inventory.potion: (inventory.potion ?? 0) + (lines.cart.quantities.potion ?? 0)
        inventory.ether: (inventory.ether ?? 0) + (lines.cart.quantities.ether ?? 0)
        inventory.herb: (inventory.herb ?? 0) + (lines.cart.quantities.herb ?? 0)
    - owner: 1
      message:
        en: Thank you! You have ${lines.paid.returned}G left.
        ja: 毎度あり！残りは${lines.paid.returned}Gだよ。
    - return: true

  pay:
    params:
      amount: integer
    mutates: [gold]
    lines:
    - set: { gold: gold - params.amount }
    - emit: play_sound
      args:
        sound: '"coin"'
    - return: gold

  quest:
  - id: board
    choice: '[...quests.map(q => ({ key: q.id, text: q.title })), { key: "back", text: { en: "Back", ja: "戻る" } }]'
    options:
      default: back
      timeout: 20.5
  - if: lines.board.selected === "back"
    return: null
  - id: chosen
    compute: quests.find(q => q.id === lines.board.selected)
  - id: accept
    owner: 0
    confirm:
      en: Take "${lines.chosen.value.title}" for ${lines.chosen.value.reward}G?
      ja: 「${lines.chosen.value.title}」を${lines.chosen.value.reward}Gで受ける？
    options:
      response:
        yes: { en: Take it, ja: 受ける }
        no: { en: Not now, ja: やめておく }
      message:
        face_tag: thinking
  - if: lines.accept.rejected
    goto: '${lines.board.visited_count < 3 ? "board" : "give_up"}'
  - owner: 1
    message:
      en: Good luck out there!
      ja: 気をつけて行っておいで！
  - return: true
  - id: give_up
    owner: 1
    message:
      en: Come back when you have made up your mind.
      ja: 決まったらまたおいで。
  - return: false

  farewell:
  - id: words
    choice:
    - { en: Goodbye., ja: さようなら。 }
    - { en: See you tomorrow., ja: また明日。 }
    options:
      default: '0'
      timeout: 5
  - owner: 1
    message: '${lines.words.selected === "1" ? "See you tomorrow!" : "Take care."}'
  - await: fade_out
  - wait: 0.5
```

## Top-level keys

| Key | Required | Description |
|---|---|---|
| `$schema` | no | URL or path of the JSON Schema the file follows. Editor hint only; kept on round-trip, otherwise ignored. |
| `version` | no | Format version the file is written in, `MAJOR.MINOR` as a quoted string: `version: '0.0'`. See [Format version](#format-version). |
| `name` | no | Free-form name of the dialogue. Must not be empty, and must not start or end with whitespace. |
| `actor.count` | no | Number of actors (`0`–`255`). Defaults to `0`: a dialogue whose messages have no `owner` needs no `actor` section. `actor` itself must not be empty (`actor: {}`); leave it out instead. Actor IDs are `0` … `count - 1`. |
| `imports` | no | Other files whose nodes, events, types and kinds of emphasis this one uses: a map of names to paths. See [Imports](#imports). |
| `types` | no | Record types the params and events use by name, in declaration order. See [Compound types](#compound-types). |
| `params` | no | Params the host gives values for (its args), in declaration order. See [Params](#params). |
| `events` | no | Events the lines send to the host, in declaration order. See [Events](#events). |
| `emphases` | no | Kinds of emphasis the texts use by name: a list of names. See [Kinds of emphasis](#kinds-of-emphasis). |
| `nodes` | yes | Map of node name to the node: a list of lines, or a map of `params`, `mutates` and `lines` (see [Node params](#node-params) and [What a node changes](#what-a-node-changes)). A node with no lines is written `[]`, not left empty (`main:`). A node named `main` is required; execution starts there, and it takes no params and no `mutates`. See [Names](#names). |

## Format version

`version` declares which version of this format the file is written in. A new MINOR only adds to the format (a key, a line type, an option); a new MAJOR may change what a file means. A parser reads every file of its MAJOR up to its own MINOR, so declare the version whose features the file uses: a parser too old for it then says so (`format version 0.3 is not supported: this diavolo reads 0.0 to 0.0; update diavolo to read this file`) instead of failing on a key it does not know. A file with no `version` is read as any version the parser reads.

The current format version is `0.0`, a draft to which the rules above do not apply yet: the format may change in any way without a new number. A file made for an earlier draft may be refused, or read with another meaning, and its `version` cannot tell. The [changelog](https://github.com/diavolo-org/diavolo/blob/main/CHANGELOG.md) lists each change to the draft.

It is versioned apart from the crates: a crate release changes it only when the format changes.

Quote it: YAML reads `0.0` as the number 0, and `1.10` as `1.1`.

## Names

Node names, line ids, item keys, param names, event names, import names and the names of kinds of emphasis all follow one rule: it starts with an ASCII letter or `_`, and contains only ASCII letters, digits and `_` (`^[A-Za-z_][A-Za-z0-9_]*$`). So `buy_potion` and `step2` are names, but `buy-potion`, `buy potion`, `2nd`, `$x` and `café` are not. Item keys may also be an index such as `"0"` or `"12"` (see [`choice`](#choice)), and param names have further limits (see [Params](#params)). What an [import](#imports) declares is named after it and a `.`: `shop.buy`.

Unknown top-level keys are rejected.

## Params

Each param is declared as `<name>: [mut ]<type>`. The host gives each one a value, its arg, when the dialogue starts.

| Type | JSON type |
|---|---|
| `string` | string |
| `integer` | integer |
| `number` | number |
| `boolean` | boolean |
| `list<T>` | array of values of type `T` |
| `map<T>` | object whose values are of type `T`, under keys the value decides |
| a type declared under `types`, such as `Quest`, or in an [import](#imports), such as `game.Quest` | object with the fields of the type |

Every declared param is required. Params are exposed to expressions as global variables. The dialogue can change only `mut` params, only with a [`set`](#set) line, and in a node other than `main` only those the node [names](#what-a-node-changes).

Since a param is a global variable, its name must follow the rule for [names](#names) and not be already taken: not a reserved word (`if`, `class`, `let`, ...), not a global defined by the runner (`lines`, `self`, `prev`, `next`, `actors`, `params`, `realtime`) and not a built-in global (`Date`, `Math`, `undefined`, ...).

### Compound types

`list<T>` and `map<T>` take any type as `T`, `list<map<integer>>` included. A record type is declared under the top-level `types` key, by a name starting with an uppercase letter, as a map of its field names to their types; a field written with `?` after its name may be left out:

```yaml
types:
  Quest:
    id: string
    reward: integer
    due?: integer
    tags: list<string>
params:
  quests: mut list<Quest>
  bag: map<integer>
```

A value is checked down to its fields when the host gives it and when the dialogue sets it:

- A record has every field that is not optional, and no other. `null` is no value of any type: leave an optional field out instead, and it is then absent (`quest.due` is `undefined`).
- The keys of a map follow the rule for [names](#names): `potion` is a key, but `"1"` or `"a b"` are not.
- A list or a map may be empty.

An error says where in the value it is, as in ``arg 'quests' at [2].reward expects a safe integer, got "100"``.

A record type must be declared, and must not contain itself, through its fields or theirs (`children: list<Tree>` in `Tree`). Neither may a field be `mut`: `mut` is written on a param, for the whole of its value.

In expressions, a list is an array, and a map or a record an object with no prototype, with its keys or fields in the order the host gave them (a record's in the order its type declares them). Reading a param twice gives the same object, unless its value changed in between.

What an expression reads is a frozen copy of the value: writing into it has no effect or throws, and it does not change when the param does. A `mut` param is changed by a [`set`](#set) line, as a whole or one key or field at a time:

```yaml
- set:
    inventory.potion: inventory.potion - 1
    player.quests: '[...player.quests, { id: "new", reward: 10 }]'
```

### Node params

A node other than `main` may take params too. It is then written as a map of `params` and `lines`; a node with neither params nor [`mutates`](#what-a-node-changes) is written as a list of its lines, as before.

```yaml
nodes:
  main:
  - call: greet
    args:
      name: player_name
      times: 2
  greet:
    params:
      name: string
      times: integer
    lines:
    - message: 'Hello, ${params.name}!'
```

A node's params are declared as the dialogue's are, with the same types (the dialogue's `types` included) and names, but never `mut`. Each `call` of the node gives every one of them a value with `args` (see [`call`](#call)). The node reads them as `params.<name>`: a read-only object of the current call's params, so a node calling itself sees its own. In `main`, `params` is empty.

### What a node changes

`main` may change every `mut` param. Any other node changes none, unless it names them in `mutates`:

```yaml
params:
  gold: mut integer
  potions: mut integer
nodes:
  main:
  - call: shop
  shop:
    mutates: [gold, potions]  # as `buy`, which it calls, changes them
    lines:
    - message: Welcome!
    - call: buy
  buy:
    mutates: [gold, potions]
    lines:
    - set: { gold: gold - 30, potions: potions + 1 }
```

So the head of a node tells all that calling it can do to the params, without reading its lines or those of the nodes it calls:

- A `set` of a param that `mutates` does not name is an error, also of only a key or a field in it (`bag.potion` needs `bag`).
- A node names what the nodes it calls name too, whether a [`call`](#call) line or an item of a [choice](#menus) calls them. A node that calls `main` names every `mut` param.
- This is checked when the dialogue is parsed, but for a `call` by a template: that is checked when the line is run, once its target is known.
- Only `mut` params can be named, each once. Naming one that is not changed is allowed, as only some of the targets of a template may change it.
- The nodes of an [import](#imports) change nothing here, as they do not see the params of this file.
- A node that only works something out needs no `mutates`: give it `params`, and let it `return` the result for its caller to set.

## Events

A dialogue asks the game to do something by sending it an event, with an [`emit` or an `await`](#emit-and-await) line. `events` declares every event the dialogue sends, so that a misspelled name or arg is an error when the file is read, and a host can check that it handles them all:

```yaml
events:
  walk_to:
    params:
      place: string
  start_battle:
    params:
      enemy: string
    result: string
  fade_out: {}
```

- The name follows the rule for [names](#names). As an event asks the game to do something, name it so: `start_battle`, not `battle_started`, which `await` would seem to wait for without sending it.
- `params` are declared as a node's are, with the same types, and never `mut`. Leave it out for an event that takes none.
- `result` is the type of what the game gives back when it is done: any type a param can have. Leave it out for an event that gives nothing back.

The declaration does not say whether a dialogue waits for the event: that is up to each line that sends it.

An event is for what happens once, or has a result. To share state with the game, use a `mut` [param](#params).

## Imports

A dialogue can call the nodes of other files, and use the events, the types and the kinds of emphasis they declare. `imports` gives each file a name, and `<import>.<name>` is a node in [`call`](#call), an event in [`emit` and `await`](#emit-and-await), a record type wherever a type is written, and a kind of emphasis in an [`<em>`](#kinds-of-emphasis):

```yaml
# intro.dialogue.yml
imports:
  game: ./game.dialogue.d.yml
  shop: ./common/shop.dialogue.yml
params:
  gold: mut integer
  quests: list<game.Quest>
nodes:
  main:
  - emit: game.shake_screen
    args:
      strength: 0.5
  - id: bought
    call: shop.buy
    args:
      gold: gold
  - set: { gold: gold - lines.bought.returned }
```

- A path is relative to the file it is written in, with `/` on every system, and names the whole file, extension included.
- An imported file can import others. A cycle is an error.
- Only what a file declares itself can be used through it, not what it imports: a file that needs `game.Quest` imports `game`.
- `goto` stays within its node.

An imported file is a [declaration file](#declaration-files) if it has no `nodes`, and otherwise a dialogue file like any other, which can also be played alone:

- Any of its nodes can be called, `main` too.
- A node sees its own file and nothing of the one that calls it: its own nodes, `lines`, `types` and `imports`, and none of the caller's params. What it needs is given as `args`, and what it decides comes back with `return`: so it cannot change the `mut` params of the caller.
- It must have no top-level `params`, as nobody would give them values. Give its nodes [params](#node-params) instead.
- Actors are shared: `owner: 1` is the same actor in both files. Its `actor.count` must not be above that of the file that imports it.
- Imported from several files, it is still one: `visited_count` of its lines counts the calls from everywhere.

The host sees an event by the name it is declared with, `shake_screen`, whatever the import is called. So files that declare an event of the same name must declare the same one: params of the same names and types, and the same type of result. Record types are the same if their fields are, whatever they are called.

### Declaration files

A file that only declares, for several dialogues to share, as TypeScript's `.d.ts` files do:

```yaml
# game.dialogue.d.yml
types:
  Quest:
    id: string
    title: string
events:
  shake_screen:
    params:
      strength: number
  start_quest:
    params:
      quest: Quest
emphases: [danger, item]
```

- It has `imports`, `types`, `events` and `emphases`, each optional, besides `$schema`, `version` and `name`. Any other key is an error.
- It imports only other declaration files.
- It cannot be played.

Declare in it what several dialogues share. What only one uses is declared in that dialogue, and can still be imported from there.

## Lines

Every line has exactly one of these keys, which decides its type:

| Key | Description | Can be used with |
|---|---|---|
| `message` | Shows a message. | `owner`, `options` |
| `choice` | Shows choices and waits for a selection. | `options` |
| `selection` | Shows items to select any number of, and waits for them to be committed. | `options` |
| `confirm` | Asks a yes/no question. | `owner`, `options` |
| `input` | Asks the player for a text, and waits for the answer. | `owner`, `options` |
| `set` | Gives `mut` params new values. | |
| `compute` | Evaluates an expression once, and keeps its value for later lines. | |
| `goto` | Jumps to a line in the current node. | |
| `call` | Calls another node. | `args` |
| `emit` | Sends an event to the game, and goes on. | `args` |
| `await` | Sends an event to the game, and waits until it is done. | `args` |
| `wait` | Goes on by itself after some time. | |
| `return` | Returns from the current node with a value. | |
| `exit` | Ends the whole dialogue with an exit code. | |

Any line can also have:

- `id`: a name for the line, used by `goto` and by `lines.<id>` in expressions. It must be unique within the node, and follow the rule for [names](#names) (`choice_a`); it cannot start with a digit, so it is never read as a line index.
- `if`: a JavaScript expression, evaluated just before the line runs. The line runs if it evaluates to `true` and is skipped if it evaluates to `false`. Any other value is an error, even a truthy or falsy one such as `1`, `''` or `undefined`: write `count > 0`, not `count`. It must not be empty, and a syntax error in it is a parse error, not an error when the line is reached.

Any other key is rejected.

### Texts

Wherever text is expected (`message`, `confirm`, choice items, `input`, `options.message.texts`, `options.response.yes/no`, and `options.initial`, `hint` and `suggestions` of an `input`), either form is accepted:

```yaml
message: Hello            # one text, shown whatever the language
```

<!-- allow-non-english: shows a multilingual text -->
```yaml
message:                  # multilingual, keyed by BCP 47 language tag
  en: Hello
  ja: こんにちは
```

A multilingual text needs at least one language. When it has no text for the language being shown, the text for a less specific tag is used (`en-US` uses `en`); failing that, the English text (`en`, or English of any region such as `en-GB`), and without English the text of the language first in tag order (`de` before `ja`, however they are written). Actors' names per language fall back the same way. Tags are canonicalized (`en-us` is read as `en-US`, `iw` as `he`), and two tags that name the same language are an error.

Text is evaluated as a JavaScript template literal, so `${expression}` is replaced with the value of the expression (e.g. `Hello ${player_name}`).

A text is parsed as the body of a template literal when the dialogue is loaded, so these are parse errors:

- A `` ` `` outside `${...}`: write it as `` \` ``.
- An escape a template literal does not accept, such as `\x4` or `\01`, or a `\` at the end.
- A `${` with no matching `}`, or one whose expression is not valid JavaScript.
- An escape for half a surrogate pair (`\uD800`) in a text with no `${...}`.
- A control character other than tab and line feed, written as is or, in a text with no `${...}`, as an escape (`\0`, `\r`). Line breaks are line feeds only.
- A bidirectional embedding, override or isolate (U+202A to U+202E, U+2066 to U+2069), or U+FEFF, written as is: these cannot be seen, and can make the text or the code in `${...}` look other than it is ([Trojan Source](https://trojansource.codes/)). Write them as escapes instead (`\u2067`), as right-to-left text may need them. The marks U+200E, U+200F and U+061C are allowed as written.

A text with no `${...}` runs no JavaScript: its escapes are resolved when it is loaded (`a\nb` is two lines, `\${x}` is `${x}` as written).

An expression containing `: ` (such as a ternary `a ? b : c`) must be quoted in YAML, e.g. `'${ok ? "yes" : "no"}'`.

#### Tags

Tags say what a part of a text is. How to show it is up to the game.

<!-- allow-non-english: shows the readings of Japanese words -->
```yaml
- message: それは……<pause seconds=0.8><ruby reading=まおう>魔王</ruby>だ。<em>絶対に</em>近づくな。
```

| Tag | Meaning |
|---|---|
| `<em>...</em>` | The words are emphasized. `kind=...`, which may be left out, says as what: see [Kinds of emphasis](#kinds-of-emphasis). |
| `<ruby reading=...>...</ruby>` | The words are read as `reading` says. |
| `<pause seconds=...>` | The speaker pauses for so many seconds, at least `0.001`. It holds nothing, and is not closed. |

- **Where**: `em` and `ruby` in a message (of any line that has one), the items of a `choice` or a `selection` written in the file, and the responses of a `confirm`; `pause` in a message only, as nothing else is typed. Anywhere else, such as in an input's `hint` or a `goto`, `<` is a character like any other.
- **Attributes** are written `name=value`. Quote a value with a space, a quote, `=`, `<` or `>` in it, as in `reading="New York"` or `reading='New York'`. A value is taken as written: it can have no `${...}` and no escapes.
- **`<` as a character**: only a `<` or `</` before an ASCII letter begins a tag, so `<3` and `a < b` are written as they are. Write `\<em>` to show `<em>` (`"\\<em>"` in double quotes of YAML).
- **Expressions**: what a `${...}` gives is shown as it is, whatever it holds, so a player's name never becomes a tag. Put the tags around it: `<em>${item}</em>`. So too with items that come from an expression.
- **Nesting**: tags can be in one another, but not in one of the same name.
- **A pause** stops the typing, whatever the `speed`. Fast-forward shortens it, and a skip passes it. At the end of a message, the message is not shown in full until it is over. For a pause between two messages, use [`wait`](#wait).

There are no tags for looks, such as a color or a size: say what the words are, and let the game decide.

##### Kinds of emphasis

To tell some emphasized words from others, such as dangers from the names of items, declare the kinds under `emphases` and name one with `kind`:

```yaml
emphases: [danger, item]
nodes:
  main:
  - message: <em kind=danger>Never</em> go near it. Take the <em kind=item>silver key</em>.
```

- The game decides once how to show each kind, such as `danger` in red. A new look needs no change in the dialogues.
- A kind that is not declared is an error, so a misspelled one is found when the file is read.
- One declared in an [import](#imports) is named after it: `<em kind=game.danger>`. The host gets the name it is declared with, `danger`, so the same name in two files is the same kind.
- Name what the words are (`danger`), not how they look (`red`).

### `message`

```yaml
- message: Hello
  owner: 0
  options:
    face_tag: happy
    speed: 1.0
    font:
      weight: 700
      color: "#ff0000"
      size: 32
    listeners: [1]
    data:
      voice: intro_01
```

| Key | Description |
|---|---|
| `owner` | Actor ID of the speaker. Leave it out for a message no actor speaks; see [Speakers](#speakers). |
| `options.kind` | `speech` (default) or `system`; see [Speakers](#speakers). |
| `options.face_tag` | The speaker's facial expression, by one of the [names of `face-tag`](https://github.com/diavolo-org/diavolo/blob/main/crates/face-tag/README.md#the-names), such as `happy` or `embarrassed`. Leave it out for the usual face. |
| `options.speed` | Typing speed factor (number). |
| `options.font.weight` | Integer (e.g. `400`, `700`). |
| `options.font.color` | String. |
| `options.font.size` | Number. |
| `options.listeners` | List of actor IDs. |
| `options.data` | The host's own data; see [Data for the host](#data-for-the-host). |

All `options` keys are optional.

#### Data for the host

`options.data` is a map of whatever the game needs to know about the message and this format has no key for, such as the voice to play, a portrait or a camera angle:

```yaml
- message: Who goes there?
  owner: 1
  options:
    data:
      voice: guard_012
      camera: { target: guard, zoom: 1.5 }
```

- The dialogue does not read it, and the host gets it as written: any JSON values, under keys of the game's choosing, which need not follow the rule for [names](#names). So a misspelled key is no error here.
- Nothing in it is evaluated: `${gold}` is these seven characters. For what depends on the state of the game, send an [event](#emit-and-await).
- It is the same in every language. For a voice per language, let the game pick the file by `voice` and its own language.
- Data about an actor, whatever they say, is better given with the actor (`actors[1].data`).

#### Speakers

A message is spoken by one of the dialogue's actors, or by none:

| Message | Written as | What it is |
|---|---|---|
| An actor's line | `owner: <actor ID>` | Part of the story, spoken by that actor. |
| Narration | no `owner` | Part of the story, spoken by no actor (e.g. "It was a quiet night."). |
| System message | no `owner`, `options.kind: system` | A message from the game itself rather than from the story (e.g. "Save the game?"). It must not have an `owner`. |

```yaml
- message: It was a quiet night.
- message: Hello.
  owner: 0
- confirm: Save the game?
  options:
    message:
      kind: system
```

The host decides how each is shown (e.g. a name box for an actor, none for narration, a separate window for a system message). A host that runs dialogues it did not write itself, such as dialogues generated by an AI agent, can refuse those that contain system messages, so that only the game shows them. Text generated by an AI agent is best given to an actor (e.g. a guide character the host defines) rather than shown as narration or a system message.

### `choice`

Choices are a map of item key to text, or a list (keys become `"0"`, `"1"`, …). It must not be empty, and the same key must not appear twice.

An item key follows the rule for [names](#names), or is an index without leading zeros (`"0"`, `"12"`) as the keys of a list choice are.

An item key is always a string, also in expressions. For a list choice, compare `lines.<id>.selected` with `"0"`, `"1"`, …, not with numbers: `lines.choice_a.selected === "0"` is `true`, `lines.choice_a.selected === 0` is `false`. In the same way, `options.default` of a list choice is written `'1'`, not `1`.

```yaml
- choice:
    tokyo: Tokyo
    kyoto: Kyoto
  options:
    message:
      owner: 0
      texts: What is the capital of Japan?
      options:
        speed: 1.0
    default: tokyo
    timeout: 10.0
```

```yaml
- choice:
  - Yes
  - No
```

| Key | Description |
|---|---|
| `options.message` | A message shown with the choices. Its text goes under `texts` (not `message`); it accepts `owner` and the same `options` as a [`message`](#message) line. |
| `options.items` | When some items are shown and can be selected. See [Conditions of items](#conditions-of-items). |
| `options.call`, `options.args` | A node to call when an item is selected, over which the choice stays. See [Menus](#menus). |
| `options.default` | Item key selected when the timeout expires. Must be one of the item keys, without a condition in `options.items`. Without it, the first item that can be selected is. |
| `options.timeout` | Seconds (a non-negative number), counted from when `options.message` is completed (typed out or skipped), or from when the line is reached without one. A choice that calls nodes cannot have it. |

The selected key is available as `lines.<id>.selected`.

#### Conditions of items

`options.items` gives some of the items conditions, by key:

```yaml
- choice:
    potion: Potion (30G)
    secret: Say the password
    leave: Leave
  options:
    items:
      potion: { enabled: gold >= 30 }
      secret: { if: knows_password }
```

| Key | Description |
|---|---|
| `if` | Whether the item is shown. `false` leaves it out. |
| `enabled` | Whether an item that is shown can be selected. `false` leaves it to be seen, e.g. grayed out, but not picked: so the player learns that it exists. |

- Both are JavaScript expressions, evaluated each time the line is reached, and must give `true` or `false` as a line's `if` must. They do not change while the choice is shown.
- They are independent of each other, and each is optional. An item not listed is always shown and can always be selected.
- For an item that `if` leaves out, `enabled` and the text are not evaluated.
- The keys of a list choice stay the same whatever is left out: they are the indexes in the list as written.
- At least one item must be left that can be selected, or the dialogue stops with an error. An item with no condition, such as `leave`, makes sure of it.
- The item of `options.default` must have no condition, as it has to be there to be picked.

#### Menus

An item can call a node: the choice then stays under what the node shows, and the player comes back to it. Choices called so open over each other, as the menus of a shop do:

```yaml
params:
  gold: mut integer
nodes:
  main:
  - choice:
      buy: Buy
      talk: Talk
      leave: Leave
    options:
      items:
        buy: { call: goods }
        talk: { call: talk }
  - message: Come again!

  goods:
    mutates: [gold]
    lines:
    - choice:
        herb: Herb (10G)
        potion: Potion (50G)
      options:
        call: sure
        args:
          item: self.selected
          price: '({ herb: 10, potion: 50 })[self.selected]'

  sure:
    params: { item: string, price: integer }
    mutates: [gold]
    lines:
    - confirm: Buy the ${params.item}?
    - if: prev.approved && gold >= params.price
      set: { gold: gold - params.price }

  talk:
  - message: Nice weather today.
```

`options.call` is for every item, and `call` of an item in `options.items` for that one instead. Each is written, with its `args`, as a [`call`](#call) line's. An item with neither, such as `leave`, closes the choice, and the dialogue goes on to the next line. Where the others have `options.call`, write `call: false` for such an item.

- The dialogue goes back to the choice when the node ends, by `return` or by reaching its last line, and when the player cancels, wherever the node, or one it called, is then. What the node did stays done: canceling undoes no `set`.
- The player cannot cancel while an [`await`](#emit-and-await) waits.
- Going back reaches the line again, as a `goto` would: `visited_count` goes up, and the line's `if`, its items and their conditions are evaluated again, so an item can no longer be `enabled` once the gold is spent. If the line's `if` is now `false`, the dialogue goes on to the next line, by which a node can close the choice that called it. Only `options.message` is not typed again: all of it is shown at once.
- `args`, and a template in `call`, are evaluated once the item is selected, so `self.selected` is its key.
- What the node returns is not used.
- The choice cannot have a `timeout`, which would start again each time the player comes back.

#### Choices from an expression

When the choices are not known until the line is reached, such as the quests open now, `choice` may be a string: a JavaScript expression evaluated each time the line is reached, which gives an array of choices. Quote it, as YAML would read `: ` in it as a key.

```yaml
- id: board
  choice: '[...quests.map(q => ({ key: q.id, text: q.title })), { key: "later", text: "Later" }]'
  options:
    default: later
    timeout: 10.0
```

Each choice is an object with a `key` and a `text`, as a [selection's items from an expression](#items-from-an-expression) are, and optionally `enabled`: a boolean, `false` for one that is shown but cannot be selected. With `options.call`, it can also have `call`: a boolean, `false` for one that goes on to the next line instead (see [Menus](#menus)). It has no other property. They are checked then, and a wrong one stops the dialogue with an error saying which. A choice needs at least one item that can be selected, and `options.default`, if written, must be the key of such a one.

`options.items` cannot be written with it: leave out the items not to show, and give the others `enabled`. To call a different node for each, give `options.call` a template, such as `${self.selected}`.

### `selection`

Items are written as a [`choice`](#choice)'s are, with the same keys, or given by a JavaScript expression (see [Items from an expression](#items-from-an-expression)). The player selects and unselects items, as many as `options.max` at once, then commits once at least `options.min` are selected.

```yaml
- selection:
    sword: Sword
    shield: Shield
    potion: Medicine
  options:
    message:
      texts: Choose up to two things to take with you.
    initial: [potion]
    min: 1
    max: 2
```

| Key | Description |
|---|---|
| `options.message` | A message shown with the items, as a choice's. The items can be selected once it has been shown in full. |
| `options.quantity` | Lets each item take a quantity, not only be selected or not (see below). |
| `options.initial` | What is selected when the line is reached: a list of keys, or with `quantity` a map of key to quantity. Each key must be one of the keys, written once, and no more than `max` selected. |
| `options.min` | How many items must be selected to commit (default 0). Not above `max`, nor above the number of items. |
| `options.max` | How many items may be selected at once (default: every item). At least 1. |
| `options.valid` | A JavaScript expression checked when the player commits (see [Quantities](#quantities)). |

The committed keys are available as `lines.<id>.selected`, an array in the order the items are written (`["sword", "potion"]`), so `lines.<id>.selected.includes("sword")` tells whether one was committed.

#### Why a selection is a line

Choosing what to take on a journey, whom to bring along, which evidence to present, or what to buy and sell in a shop is a dialogue too. The game puts a question, the player answers, and the answer decides what happens next. Only the type of the answer changes:

| Line | Answer |
|---|---|
| `confirm` | yes or no |
| `choice` | one key |
| `selection` | a quantity for each key |

Games usually build these as screens of their own, apart from the dialogue, for they need their own layout and their own data. Yet to the player, the shopkeeper's greeting, the purchase and "not enough gold" are one conversation. A selection line keeps them together, and splits the work this way:

- **The dialogue decides what is asked**: the items, how many of each may be taken (`quantity`), how many in all (`min`, `max`, `quantity.total`), and which answers are refused (`valid`). The runner keeps the state and enforces these rules, so every host gets them right the same way.
- **The game carries the answer out, and draws it**: a commit only records the answer, as `lines.<id>.selected` and `lines.<id>.quantities`. Changing the inventory or the gold is up to later lines (`set`) or the host. How the items look (a list, a grid, icons, prices) is up to the host too, which reads them from the view.

#### Quantities

Each item of a selection has a quantity: an integer, 0 when it is not selected. Without `options.quantity` it is 0 or 1. With it, it is any integer in the item's range, negative ones included: a shop can let the player buy (`20`) or sell (`-20`) in one line.

```yaml
- selection:
    potion: Potion
    ether: Ether
  options:
    quantity:
      min: -inventory.potion        # sell as many as the player has
      max: 20
      items:
        ether: { min: 0, max: 'Math.floor(gold / 50)' }
    initial: { potion: 3 }
```

| Key | Description |
|---|---|
| `options.quantity.min` | The least quantity of every item (default 0). Not above 0. |
| `options.quantity.max` | The most quantity of every item (default 1). Not below 0. |
| `options.quantity.items` | The range of some items, by key, with `min` and `max`; a bound left out is the line's. |
| `options.quantity.total` | The range of the sum of every item's quantity, negative ones included, with `min` and `max` (each optional, unbounded where left out). |

Every range includes 0, which leaves an item unselected, and lies within ±9007199254740991 (`Number.MAX_SAFE_INTEGER`). `options.min` and `options.max` count the items selected, whatever their quantities.

A bound written as a string is a JavaScript [expression](#expressions), evaluated each time the line is reached, once for the line's own `min` and `max` and once for each item's: a shop's range can follow what the player has. Its value must be an integer within that range, `min` not above 0 and `max` not below it, or reaching the line is an error. A quantity in `initial` is checked against the bounds written as numbers when the dialogue is read; against one written as an expression, it is brought within the range when the line is reached (an initial `potion: -3` with `min: -inventory.potion` starts at `-1` when the player has one).

`options.quantity.total` bounds the sum of the quantities: buying 5 and selling 3 sums to 2. Unlike an item's range it need not include 0 (`min: 1` makes the player take something), and its ends may be expressions too. The player cannot change a quantity so that the sum moves further outside the range, or jumps over it to the other side, and cannot commit until it is within. A sum outside from the start (e.g. with `min: 1` and nothing selected) may only move toward it.

`options.valid` is a JavaScript expression evaluated when the player commits, after `min`, `max` and `total` are met, for what they cannot say, such as a price: in it, `self.selected` and `self.quantities` are what is about to be committed. `false` refuses the commit and the selection stays open (the host can tell the player why); `true` commits. Any other value is an error.

```yaml
- selection:
    potion: Potion (50G)
    ether: Ether (200G)
  options:
    quantity:
      max: 9
      total: { max: bag.room }
    valid: 'gold >= 50 * (self.quantities.potion ?? 0) + 200 * (self.quantities.ether ?? 0)'
```

The committed quantities are available as `lines.<id>.quantities`, an object of key to quantity holding only the selected items, in the order they are written (`{"potion": -3}`). `selected` holds the same keys.

#### Items from an expression

When the items are not known until the line is reached, such as the player's own inventory to sell from, `selection` may be a string: a JavaScript expression evaluated each time the line is reached, which gives an array of items. Quote it, as YAML would read `: ` in it as a key.

```yaml
- id: sell
  selection: 'inventory.map(item => ({ key: item.id, text: item.name, min: -item.count, max: 0 }))'
  options:
    quantity: {}
    valid: ...
```

Each item is an object with these properties, and no others (a [choice's](#choices-from-an-expression) has `key`, `text` and `enabled`):

<!-- allow-non-english: shows a multilingual text -->
| Property | Required | Value |
| --- | --- | --- |
| `key` | yes | A string, a valid key, unique among the items. |
| `text` | yes | A string, or an object of language tag to string (`{ en: "Ether", ja: "エーテル" }`). |
| `min`, `max` | no | The item's range, in place of `options.quantity.min` and `max`, under the same rules. Only with `options.quantity`. |
| `initial` | no | The quantity it starts with: an integer, or `true` for 1. Brought within its range, as `options.initial` is. |

The items are known only then, so they are checked then, and a wrong one stops the dialogue with an error saying which: not an array, a missing or invalid key, a key given twice, an unknown property, a bound on the wrong side of 0, `options.min` above the number of items, or more items starting selected than `options.max` allows. For the same reason `options.initial` and `options.quantity.items`, which name items, cannot be written: each item gives its own `initial`, `min` and `max`. The array may be empty: the selection is then committed with nothing selected, if `options.min` allows it.

Without `options.max`, every item given may be selected.

### `confirm`

```yaml
- confirm: Is this okay?
  owner: 0
  options:
    response:
      yes: Yes
      no: No
    message:
      speed: 1.0
```

| Key | Description |
|---|---|
| `owner` | Actor ID of the speaker. Leave it out for a message no actor speaks; see [Speakers](#speakers). |
| `options.response.yes` / `no` | Texts of the two answers. Both are required when `response` is given. |
| `options.message` | The same options as a [`message`](#message) line (`kind`, `face_tag`, `speed`, `font`, `listeners`, `data`). |

The answer is available as `lines.<id>.approved` / `lines.<id>.rejected`.

### `input`

Asks the player for a text.

<!-- allow-non-english: shows multilingual texts -->
```yaml
- id: code
  input:
    en: Enter the four digits on the door.
    ja: 扉に書かれた4桁の数字を入力してください。
  owner: 1
  options:
    pattern: '[0-9]{4}'
    normalize: nfkc
    keyboard: numeric
    hint:
      en: Four digits, such as 0123
      ja: 0123のような4桁の数字
- if: lines.code.value === "4096"
  message: { en: The door opens., ja: 扉が開いた。 }
```

- **The value** is the question, a message as `confirm`'s is, with `owner` and `options.message`. The answer is given once it has been shown in full.
- **The answer** is a string, read as `lines.<id>.value`. Numbers are for `selection`, which knows their range; others can be converted (`Number(lines.age.value)`).
- **The host edits the text**, with its own text field and input method, and submits the whole. The dialogue does not see it before that.

| Option | Default | Description |
|---|---|---|
| `initial` | empty | A text: what the field starts with. It is not checked until it is submitted. |
| `hint` | none | A text: what is expected, to show by the field. When to show it is up to the host: always, or once an answer is refused. |
| `suggestions` | none | A list of texts: answers the host may offer. Any other is taken too. |
| `keyboard` | `text` | The keyboard to offer (see [Keyboard](#keyboard)). |
| `trim` | `true` | Whether whitespace around the answer is removed. |
| `normalize` | `nfc` | The Unicode form the answer is brought into: `nfc` or `nfkc`. |
| `min_length`, `max_length` | 1, none | How many characters are taken, as the player sees them (grapheme clusters). |
| `pattern` | none | A regular expression the whole answer has to match. |
| `valid` | none | A JavaScript expression, as a [selection's](#selection). |
| `message` | none | The same options as a [`message`](#message) line (`kind`, `face_tag`, `speed`, `font`, `listeners`, `data`). |

`initial`, `hint` and each of `suggestions` are texts as any other: per language, and with `${...}`, evaluated when the line is reached.

<!-- allow-non-english: shows multilingual texts -->
```yaml
- id: name
  input: { en: What is your name?, ja: お名前は？ }
  options:
    max_length: 12
    suggestions:
    - { en: Alex, ja: アレックス }
    - { en: Robin, ja: ロビン }
```

A suggestion the player picks is an answer as if typed: it is checked in the same way, and `lines.<id>.value` is its text in the language shown. When later lines have to tell which one was picked, use a `choice`, whose keys are the same in every language.

#### Checking an answer

A submitted answer goes through these steps, and the first that fails refuses it:

1. **Characters**: line breaks, other control characters, bidirectional controls and U+FEFF are refused.
2. **Clean up**: it is normalized, then trimmed. All later steps, and `lines.<id>.value`, see the result.
   - `nfc` makes characters that look the same be the same, however they were typed.
   - `nfkc` also makes full-width letters and digits half-width, as Japanese input methods type them, and half-width kana full-width. It changes other characters too (a circled 1 becomes `1`), so it is for codes and numbers, not for names.
3. **Length**: `min_length`, then `max_length`. As `min_length` is 1, an empty answer is refused, and with `trim` a blank one. With `min_length: 0` the question may be left unanswered: an empty answer then skips the next step.
4. **`pattern`**: a JavaScript regular expression with the `v` flag, matched against the whole answer as HTML's `pattern` is, and written without `/`: `'[0-9]{4}'` takes four digits and nothing around them. `\p{L}` is a letter of any language, and `(?i:yes|no)` ignores case.
5. **`valid`**, for what the others cannot say, such as a comparison with a param. `self.value` is the answer. `false` refuses it, `true` takes it, and any other value is an error.

A refused answer changes nothing in the dialogue, and the question stays open. The host is told which step refused it, until the next submission, and words that itself or shows `hint`.

These limit what can be answered at all. They are not for telling a right answer from a wrong one: to let the player get a riddle wrong, take any text and look at it in a later line's `if`. And when the player is to see the answers and pick one, that is a `choice`.

#### Keyboard

`keyboard` says which on-screen keyboard suits the answer. The names are those of HTML's [`inputmode`](https://developer.mozilla.org/docs/Web/HTML/Global_attributes/inputmode), so that a web host can pass them on, and each has a counterpart on iOS and Android:

| `keyboard` | For |
|---|---|
| `text` | Anything: the usual keyboard of the player's language |
| `numeric` | Digits, such as a code |
| `decimal` | Numbers with a decimal separator, which is `,` in some languages |
| `tel` | Digits, `*` and `#` |
| `email` | Text with `@` at hand |
| `url` | Text with `/` and `.` at hand |

- **It is a hint, and checks nothing**: the player may have a real keyboard, or paste. What is taken is up to `pattern`. Neither is the keyboard guessed from `pattern`.
- **A host may ignore it**, as a terminal does.
- `numeric` often has no minus sign: use `text` when an answer may be negative.
- `inputmode`'s `search` and `none` are left out: one is about the key that submits, the other about a host that draws its own keyboard.

### `set`

Gives [`mut` params](#params) new values. It is a map of what to set to its new value, which is a JavaScript expression (a string), or a number or a boolean as it is:

```yaml
- set:
    gold: gold - 30
    visited: true
    player.bag.ether: 3
```

- What is set is a param, or a key or a field in one: `player.bag.ether` is the key `ether` of the map `bag` of the param `player`. The names are fixed: where only an expression can tell the key, set the whole map, as in ``bag: '({ ...bag, [item]: 1 })'``.
- **A list is set only as a whole**, and nothing in it by itself: `quests: '[...quests, { id: "new", reward: 10 }]'` adds to one, and `quests: quests.filter(q => q.id !== "done")` takes from one.
- To take away a key of a map or an optional field, set what holds it to a value without it.
- A string value is an expression, as in `return`: write a text as `'"Alice"'`.
- **Every value is evaluated before any is set**: `{ a: b, b: a }` swaps the two, and the order they are written in does not matter. Since one cannot see the other's new value, two of them may not overlap, such as `player` and `player.name`.
- **Either all are set or none**. It is an error, and nothing is set, if a value does not fit its [type](#params), or if there is nothing to set it in: `bags.a.potion` needs `bags` to have an `a` already, while `bags.a` does not.
- The host is told of each param that changed once, with its whole new value.

Neither the params of a node (`params`) nor anything of the lines can be set.

### `compute`

Evaluates a JavaScript expression when the line is run, and keeps its value as `lines.<id>.value`. The line must have an `id`:

```yaml
- id: damage
  compute: Math.max(1, params.attack - defense) + Math.floor(Math.random() * 3)
- message: ${lines.damage.value} damage!
- set: { hp: hp - lines.damage.value }
```

Use it for what must not be evaluated again, such as a random number or a value from before a param changes, and to give a long expression a name. Like every property of `lines`, the value is seen only in the same node, and each visit gives a new one.

It is the only line that can read what differs each time it is read: a random number (`Math.random()`) and the real time (`realtime.now()`). In any other line they are errors, when the dialogue is parsed or, where the code does not show it, when the line is run. A text in several languages is evaluated in each, for one, so a number drawn in it would be another one in every language. Draw it first, and use the value kept:

```yaml
- id: dice
  compute: Math.floor(Math.random() * 6) + 1
- if: lines.dice.value === 6
  message: { en: "A ${lines.dice.value}!", fr: "Un ${lines.dice.value} !" }
```

The numbers come from a seed, which the host may give, so that a dialogue can be played the same way again.

The value is a copy, taken when the line is run and frozen. It must be data: a string, a number, a boolean, `null`, `undefined`, a `bigint`, a `Temporal` value, or arrays and plain objects of these. A function, a `Date`, a `Map` or a promise is an error, as is an object that holds itself.

### `goto`

Jumps to a line in the current node, by index (counted from 0) or by `id`. The value is one of:

- A number, or a string of digits without leading zeros (`'1'`, `'0'`): a line index. `'007'` is not accepted, as `lines['007']` is not a line either.
- A line id (`choice_a`).
- A template, a [text](#texts) containing `${...}`: evaluated when the line is run, and its result is read as an index or an id in the same way.

A string with no `${...}` is a text too: its escapes are resolved before it is read (`'\x31'` is `1`).

Any other string (`foo-bar`, `'+1'`, `'007'`) is a parse error. Fixed indexes and ids must name a line of the same node; this is checked when the dialogue is loaded. A template's result is checked when the line is run, and an unknown target is an error then.

```yaml
- goto: 0
- goto: choice_a
- goto: '${score > 10 ? "high" : "low"}'
```

### `call`

Calls a node by name. When the called node returns (by `return` or by reaching its last line), execution continues with the next line. The value is a [text](#texts). With no `${...}`, it is the node name once its escapes are resolved (`'\x66oo'` is `foo`), and must follow the rule for [names](#names); otherwise it is evaluated as a template when the line is run, and its result is the node name.

```yaml
- call: foo
- call: '${lines.choice_a.selected === "foo" ? "foo" : "bar"}'
- call: shop.buy
```

`shop.buy` is the node `buy` of the file [imported](#imports) as `shop`. A template can give such a name too.

The node called is available, as it is named here, as `lines.<id>.target` on the `call` line, from its visit on (before the node returns).

A node that takes [params](#node-params) is called with `args`: a value for each of its params, and for nothing else. Each value is evaluated as a JavaScript expression, as the value of `return` is, in the order written, before the node is called; its result must be of the param's type, as an arg from the host must.

```yaml
- call: greet
  args:
    name: '"Alice"'
    times: score + 1
```

### `emit` and `await`

Send an [event](#events) to the game. `emit` goes on to the next line at once; `await` waits until the game has completed the event, which also gives its result:

```yaml
- emit: walk_to
  args:
    place: '"door"'
- message: Come with me.
- id: battle
  await: start_battle
  args:
    enemy: '"slime"'
- if: lines.battle.result === "win"
  message: You won!
```

The value is the name of a declared event, not a template: of this file, or of an [import](#imports) (`game.shake_screen`). `args` are as a [`call`](#call)'s: a value for each param of the event, and for nothing else, whose type is checked when the line is run.

Either line can send any event, with a `result` or not, as a function can be called without using what it returns.

- While an `await` waits, the player's inputs do nothing. There is no time limit, as a dialogue cannot know how long a battle takes: the dialogue waits until the game completes the event, or stops it.
- Skipping and fast-forward do not drop events.
- Changes to `mut` params made before an event reach the game before it.

Later lines can look at the event a line sent last. `lines.<id>.completed` says whether the game has completed it, so a dialogue can go on while the game does what an `emit` asked, and see how far it is:

```yaml
- id: walk
  emit: walk_to
  args:
    place: '"garden"'
- message: Nice weather today.
- if: '!lines.walk.completed'
  message: Hey, wait for me!
```

- Once the event is completed, its result is `lines.<id>.result`. Reading it before is an error, rather than an `undefined` that goes unnoticed: use `await`, or look at `completed` first. It can only happen after an `emit`, as an `await` is completed before the next line runs.
- `completed` is read when a line runs, as everything else is: a message being shown does not change when the event is completed.
- `completed` is no way to wait on its own. The game cannot complete the event while lines run, so a `goto` that loops until it is `true` would never end, and is stopped as any loop without a line that waits. Use `await`.
- `completed` stays `false` when the game never completes the event.

An `await` is needed where a later line depends on what the game did: lines that do not wait run at once, so after an `emit` an `if` about the battle would be evaluated before the battle starts.

### `wait`

Waits for some seconds, then goes on by itself: for a pause between two messages, or after an effect.

```yaml
- emit: play_sound
  args:
    sound: '"thunder"'
- wait: 0.8
- message: What was that?
```

- The value is a number of seconds, at least `0.001`.
- It is the dialogue's time, as a choice's `timeout` is: it stops while the game is paused.
- No message is shown meanwhile, and what the player does has no effect, but for fast-forward, which shortens the wait as it does typing, and for canceling back to a [menu](#menus).
- To wait until the game has done something, however long that takes, use [`await`](#emit-and-await).

### `return`

Returns from the current node. The value is evaluated as a JavaScript expression (not a template), so a string must be quoted inside it. Like a [`compute`](#compute)'s, it must be data, and is a frozen copy: returning a function, a `Date` or a `Map` is an error. `null` returns `undefined`. The returned value is available as `lines.<id>.returned` on the `call` line.

```yaml
- return: 42
- return: score > 10
- return: '"done"'
```

Reaching the last line of a node returns `undefined`. Returning from `main` ends the dialogue.

### `exit`

Ends the whole dialogue. The value is an exit code from `0` to `255`, written without a decimal point, or a string evaluated as a JavaScript expression. The string's result must be a number that is an integer from `0` to `255`; any other result, such as `300`, `1.5` or `undefined`, is an error when the line runs.

```yaml
- exit: 0
- exit: 'score > 10 ? 0 : 1'
```

## Expressions

JavaScript is evaluated in these places:

| Where | How |
|---|---|
| Texts, `goto`, `call` (also of a choice) | Template literal: `${...}` is replaced |
| `if` (of a line, or of a choice's item), `enabled`, `set` (strings), `compute`, `return`, `exit` (string), `args` of `call` (also of a choice), `emit` and `await` | The whole value is one JavaScript expression |

An expression is evaluated as one, as if in parentheses: `{a: 1}` is an object, not a block, and statements such as `let a = 1; a` are not allowed. None of them may be empty or hold a bidirectional control as written (U+202A to U+202E, U+2066 to U+2069; in a string, write one as an escape such as `\u2067`), and every one is checked for syntax errors when the dialogue is parsed, with the same parser the engine runs it with (Boa), not when the line is reached.

An expression gives a value and changes nothing: only `set` lines change the state of a dialogue. So these are errors when the dialogue is parsed, in any expression and any `${...}`:

- Assignments (`a = 1`, `a += 1`, `a++`) and `delete`.
- Functions with a body of statements: `function`, methods, getters, and arrow functions written with `{ }`. An arrow function that is one expression can be used, as in `quests.filter(q => q.open)`.
- Classes.

Neither can a function that an expression calls change anything another one reads: the global object, the built-in ones (`Math`, `Array.prototype`, ...) and all that lines keep are frozen. `Reflect.set(globalThis, "x", 1)` gives `false`, and `Object.assign(Math, ...)` throws. What an expression makes itself, it can change: `[...list].sort()`.

`Math.random` and `realtime` can be used only in a [`compute`](#compute) line.

`eval` and `Function` throw, as code in a string cannot be checked. A `fetch` or a timer does not exist: what takes time or comes from outside is asked of the game with an [event](#emit-and-await).

These globals are available:

| Global | Description |
|---|---|
| each of the dialogue's params | Its value, read-only. A [`set`](#set) line changes it if it is declared `mut`. |
| `params` | The current node's params, by name (`params.name`). Read-only. |
| `lines` | Lines of the current node, by index (`lines[0]`) and by `id` (`lines.choice_a`). |
| `self` | The current line. |
| `prev` | The previous line in the current node. |
| `next` | The next line in the current node. |
| `actors` | The actors the host gave, by actor ID (`actors[1]`), each with `id`, `name` and, if the host gave one, `data` (its own data about the actor, e.g. `actors[1].data.portrait`). In the text of one language `name` is the name in that language; elsewhere it is the name in the engine's language. Read-only. |
| `realtime` | The real time: `realtime.now()` gives it as a `Temporal.Instant`, as the host's clock tells it now (in milliseconds). Unlike `Temporal.Now` and `Date.now()`, which give the dialogue's time, it moves while the game is paused and while a script runs, so it differs from run to run: it is for what really depends on the time of day or the date (`realtime.now().toZonedDateTimeISO('UTC').hour`), not for timing the dialogue. Only in a [`compute`](#compute) line. Read-only. |

Each line object has:

| Property | Lines | Description |
|---|---|---|
| `id` | all | Line ID, or `null` if none was given. |
| `visited` | all | Whether the line has been visited. |
| `visited_count` | all | Number of visits. |
| `visited_in_call` / `visited_count_in_call` | all | The same, counting only the current call's own visits: not those of an earlier call of the node, nor of its nested calls when it calls itself. |
| `entered_count` / `entered_count_in_call` | `self` only | Number of times the line has been entered, this time included: `visited_count + 1` / `visited_count_in_call + 1`, or the same as them in the line's `options.valid` and in the args a choice's item calls a node with, where they count this time already. Not on `lines[...]`, `prev` or `next`. Reading them in the line's `if` is an error, since the line has not been entered yet: use `visited_count` / `visited_count_in_call` there. |
| `selected` | `choice` | Selected item key, a string (`"0"` for the first item of a list choice). |
| `selected_at` | `choice` | `Temporal.Instant` of the selection. |
| `selected` | `selection` | Committed keys, an array of strings in the order the items are written. |
| `quantities` | `selection` | Committed quantities, an object of key to quantity holding only the selected items (each `1` without `options.quantity`). |
| `selected_at` | `selection` | `Temporal.Instant` of the commit. |
| `approved` / `rejected` | `confirm` | The answer. |
| `value` | `input` | The answer, a string. |
| `value` | `compute` | Value of the expression on the last visit, frozen. |
| `target` | `goto` | Line jumped to on the last visit, after evaluating a template: a number for an index, a string for an id, so `lines[target]` is that line. |
| `target` | `call` | Node called on the last visit, after evaluating a template: a string. |
| `args` | `call` | The value each param of the called node got on the last visit, as in its `params`: read-only, in the order the node declares them, `{}` if it takes none. |
| `returned` | `call` | Value returned by the called node. |
| `returned_at` | `call` | `Temporal.Instant` of the return. |
| `args` | `emit`, `await` | The value each param of the event got on the last visit: read-only, in the order the event declares them, `{}` if it takes none. |
| `completed` | `emit`, `await` | Whether the event sent on the last visit has been completed; `false` before the first visit. |
| `result` | `emit`, `await` | The event's result, read-only, once it is completed; `undefined` for an event without one. Reading it after the event is sent and before it is completed is an error. |
| `completed_at` | `emit`, `await` | `Temporal.Instant` of the completion. |

Properties that have no value yet (e.g. `selected` before a selection) are `undefined`.

The times (`selected_at`, `returned_at`, `completed_at`) are on the dialogue's time, as `Temporal.Now.instant()` and `Date.now()` are: it only moves as the host advances it. An instant cannot be subtracted with `-`: take the time between two with `until`/`since`, e.g. `lines.b.selected_at.since(lines.a.selected_at).total('seconds')`, and compare them with `Temporal.Instant.compare(a, b)`.

`visited`, `visited_count` and `entered_count` count every visit to the line; their `_in_call` forms count only the current call's. The other properties come from the line's latest visit by the current call of the node, and are `undefined` before it visits the line: each call starts afresh, and sees neither the answers given in an earlier one nor, when the node calls itself, those of its nested calls. What has to last from one call to the next is `return`ed, or kept in a `mut` [param](#params).

## Validation

Parsing fails when:

- `version` is not a quoted `MAJOR.MINOR`, or is a version the parser does not read. This is reported before anything else in the file.
- `nodes.main` is missing or takes params, or a node name is written twice.
- A key is written with no value (`params:`, `main:`, `args:`, `speed: null`), except within a message's `data`: leave an optional key out, and write an empty map or list as `{}` or `[]`.
- A node name, line id, item key, param name, event name or import name does not follow the rule for [names](#names).
- A node written as a map has no `lines`, a key other than `params`, `mutates` and `lines`, or a `mut` param.
- `mutates` is written on `main`, names a param twice, or names one that is not declared or not `mut`.
- A node other than `main` sets a param its `mutates` does not name, or calls, by a name that is not a template, a node that may change one.
- A line has none of, or more than one of, the line type keys.
- `owner` is used with a line other than `message` / `confirm` / `input`, or `options` with a line other than `message` / `choice` / `selection` / `confirm` / `input`.
- A choice or selection list or map is empty, or a map has the same key twice.
- A type is unknown, or names a record type not declared under `types`.
- An import path is not a relative path of a file with `/`, or the file cannot be read or is wrong itself.
- An imported file imports itself, through others or not, is a dialogue with top-level `params` or with a higher `actor.count`, or is a dialogue imported by a declaration file.
- A name after an import (`shop.buy`) is of no import, or of nothing the imported file declares itself.
- Two of the files, imported ones included, declare different events of the same name.
- A record type name does not start with an uppercase letter, a field name does not follow the rule for [names](#names), a field is `mut`, a field is declared twice (`due` and `due?`), or a record type contains itself.
- A selection's options contradict themselves or its items: `max` is 0, `min` is above `max` or above the number of items, `initial` names a key that is not an item, names one twice or selects more than `max`, `initial` is a map without `quantity` or a list with it, a quantity range leaves out 0, a quantity in `initial` is outside its range, `quantity.items` names a key that is not an item, or `quantity.total.min` is above `quantity.total.max`.
- A selection whose items come from an expression has `options.initial` or `options.quantity.items`.
- An input's `max_length` is 0, its `min_length` is above its `max_length`, its `suggestions` is empty, or its `pattern` is empty, holds a bidirectional control as written, or is not a valid regular expression.
- A number that must be an integer (`owner`, `actor.count`, `font.weight`, `listeners`, `goto`, `exit`, a selection's `min`, `max` and quantities, an input's `min_length` and `max_length`) is written with a decimal point (`1.0`).
- `args` is used with a line other than `call` / `emit` / `await`.
- An event has a key other than `params` and `result`, or a `mut` param.
- An `emit` or an `await` names an event not declared under `events`, gives an arg that is not a param of the event, or gives no arg for one of them.
- An `owner` is `actor.count` or greater.
- A system message (`options.kind: system`) has an `owner`.
- A choice's `options.default` is not one of its item keys, or has a condition in `options.items`.
- A choice's `options.items` names a key that is not an item, or is written though the items come from an expression.
- A choice, or an item in its `options.items`, has `args` without a `call` beside it, or a choice has both a `timeout` and a `call`, its own or an item's.
- Two lines in the same node have the same `id` (the same `id` in different nodes is fine).
- `options.timeout` is negative or too large, or `wait` is less than `0.001` or too large.
- A `goto` value is neither an index, a line id nor a template.
- A `goto` with a fixed index or id names no line of its node.
- A `call` value, of a line or of a choice, that is not a template names no node, or is empty.
- A `call` value that is not a template gives an arg that is not a param of the node, or gives no arg for one of them.
- A text (in a message, choice, response, `goto` or `call`) is not the body of a valid template literal, or holds a character it may not; see [Texts](#texts).
- A [tag](#tags) is unknown, is not closed or not in order, is in one of the same name, lacks an attribute, has one it does not know or a wrong value, or is a `pause` outside a message.
- An `<em>` has a `kind` not declared under `emphases`, or `emphases` declares one twice.
- A `set` sets nothing, sets the same thing twice or both a value and something in it (`player` and `player.name`), or sets a param that is not declared or not `mut`, a field its type does not declare, or something in a list or in a value that is no map or record.
- A `compute` has no `id`.
- `Math.random` or `realtime` is used in a line other than `compute`.
- JavaScript code (`if`, `enabled`, `set`, `compute`, `return`, `exit`, `args`, `${...}`) has a syntax error, is not one expression, holds an assignment, a `delete`, a function with a body of statements or a class, or holds a bidirectional control as written.

`goto` and `call` templates are checked for syntax at parse time, but their result only when the line is run: an unknown target is an error then, as are `args` that do not match the params of the node a template names. The type of an arg, of a node or an event, is checked only when the line is run.

## JSON Schema

[`schema/dialogue.schema.json`](schema/dialogue.schema.json) describes the format for editors (completion and checks while writing YAML). With the YAML language server, put this at the top of a dialogue file:

```yaml
# yaml-language-server: $schema=<path or URL to>/dialogue.schema.json
```

Or map the [file naming](#file-naming) pattern to the schema in the editor settings, e.g. in VS Code with the YAML extension:

```json
"yaml.schemas": {
  "<path or URL to>/dialogue.schema.json": ["*.dialogue.yml"],
  "<path or URL to>/declarations.schema.json": ["*.dialogue.d.yml"]
}
```

[`schema/declarations.schema.json`](schema/declarations.schema.json) is the one of [declaration files](#declaration-files).

The schemas check structure only. Whatever they reject, the parser rejects too; these are checked by the parser alone:

- An `owner` is `actor.count` or greater.
- A system message (`options.kind: system`) has an `owner`.
- A choice's `options.default` is not one of its item keys, or has a condition in `options.items`, or `options.items` names a key that is not an item.
- A selection's `options.initial` or `options.quantity.items` names a key that is not an item, `options.min` is above `options.max` or above the number of items, `options.initial` selects more than `options.max`, a quantity in `options.initial` is outside its item's range, or `quantity.total.min` is above `quantity.total.max`.
- An input's `options.min_length` is above its `options.max_length`, or its `options.pattern` is not a valid regular expression.
- Two lines in the same node have the same `id`.
- A key is written twice in the same map (a param, an arg, a node, an item key, a language, an option, ...), a field is declared twice (`due` and `due?`), a language is given under two spellings (`en` and `EN`, or `he` and `iw`), or a language tag is not well-formed.
- A `goto` with a fixed index or id names no line of its node, or a `goto` or `call` text with no `${...}` is no target once its escapes are resolved (`'a\x2Db'` is `a-b`).
- A `call` value, of a line or of a choice, that is not a template names no node, or gives `args` that do not match its params.
- An `emit` or an `await` names an event not declared under `events`, or gives `args` that do not match its params.
- A text is not the body of a valid template literal, or holds a control character from an escape (`\0`), or has a wrong [tag](#tags) or an undeclared kind of emphasis.
- A `set` sets the same thing twice or both a value and something in it, or something that its param's type does not have or that is not `mut`.
- JavaScript code has a syntax error, is not one expression, or holds an assignment, a `delete`, a function with a body of statements or a class.
- A number that must be an integer is written with a decimal point (`1.0`): JSON does not tell `1.0` from `1`. This applies to `owner`, `actor.count`, `font.weight`, `listeners`, `goto`, `exit`, a selection's `min`, `max` and quantities, and an input's `min_length` and `max_length`.
- An `options.timeout` or a `wait` too large to be held as seconds (from `2^64`, which a number such as `18446744073709551615` rounds to).
- Anything about the imported files: that they exist and can be imported, that a name after an import (`shop.buy`) is declared there, and that events of the same name are the same.
- A param, a field or an event's `result` names a record type not declared under `types`, a record type contains itself, or the `<` and `>` of a type do not pair up.

The schema does check that a selection's `options.initial` is a list without `options.quantity` and a map with it, and that a selection whose items come from an expression has neither `options.initial` nor `options.quantity.items`.

Both reject a key written with no value (`name:`, `speed: null`, `params:`, `main:`, `args:`): leave an optional key out instead, and write an empty map or list as `{}` or `[]`. And both take only a string where one is expected: quote `name: '1'`.

`tests/schema.rs` checks the README examples, the tester example and a list of valid and invalid cases against both the schema and the parser. When the format changes, update the schema until those tests pass.
