# Design: input, events, and nodes of other files

Status: draft, nothing here is implemented. Once it is, the
[format's description](../../crates/dialogue/README.md) takes over and this file is removed.

| Addition | For | Written as |
|---|---|---|
| [`event`](#event) | Telling the game that something happens, and optionally waiting for its result | a line, and a top-level `events` |
| [`input`](#input) | Asking the player for a text | a line |
| [`imports`](#imports) | Calling nodes of other files | a top-level key, and `call` |

All three only add to the format: files without them read as before.

## `event`

```yaml
events:
  shake_screen:
    params:
      strength: number
  start_battle:
    params:
      enemy: string
    returns: string
nodes:
  main:
  - event: shake_screen
    args:
      strength: '0.5'
  - id: battle
    event: start_battle
    args:
      enemy: '"slime"'
  - if: lines.battle.returned === "win"
    message: You won!
```

- **Declared**: `events` lists every event a dialogue sends, so that a misspelled name or arg is an
  error when the file is read, and a host can check that it handles them all. Names follow the
  rule for names, and `params` is as a node's: the same types, never `mut`.
- **The line**: `event` is a declared name, not a template. `args` is as a `call`'s.
- **Without `returns`**, the dialogue tells the host and goes on at once.
- **With `returns`**, it waits until the host gives a result of that type, read as
  `lines.<id>.returned`, as a `call`'s. There is one way to wait, so there is no option for it: an
  event that has nothing to say but "done" returns a `boolean`.
- **While it waits**, the view is one of its own (`View::Event`), time goes on, and the player's
  inputs are rejected. A result of the wrong type is rejected and it keeps waiting.
- **Skipping and fast-forward** do not drop events.

A `mut` param stays the way to share state. An event is for what happens once, or has a result.

### Host

| Crate | Sent | Result |
|---|---|---|
| `diavolo` | `Runner::take_events` | `Action::Return(json)` |
| `diavolo-player` | `PlayerEvent::Event { name, args, waits }` | `Input::Return(json)` |
| `bevy-diavolo` | a `DialogueEvent` message | `DialogueCommand::Input` |

Events and changes of args must reach the host in the order they happen. `ArgsChanged` now gathers
every change of one input, so the changes made before an event have to be sent before it.

`diavolo play` shows events in its log, and asks for the result of one that waits.

## `input`

```yaml
- id: name
  input: What is your name?
  owner: 1
  options:
    initial: Alex
    max_length: 12
    valid: self.value.trim() !== ""
- message: Nice to meet you, ${lines.name.value}!
```

- **The value** is the question, a message as `confirm`'s is, with `owner` and `options.message`.
- **The answer** is a string, read as `lines.<id>.value`. Numbers are for `selection`, which knows
  their range; others can be converted (`Number(lines.age.value)`) and checked with `pattern` or `valid`.
- **The host edits the text**, with its own text field and input method, and submits the whole.
  The runner does not see it before that.
- **`initial`** is what the field starts with: a text, so per language and with `${...}`.
- **`min_length`, `max_length`** count characters as the player sees them (grapheme clusters), 0 and
  unlimited by default. The view gives them, so that the host can limit its field.
- **`pattern`** is a JavaScript regular expression that the whole answer has to match, as in HTML's
  `pattern`: `'[0-9]{4}'` takes four digits and nothing around them. It is matched with the `v`
  flag, and a syntax error in it is an error when the file is read.
- **`enum`** lists the only answers taken, compared exactly: `[north, south]`. The host may offer
  them as completions. It cannot be written with `pattern`, and each entry is written once and
  within `min_length` and `max_length`.
- **`valid`** is as a selection's, for what the others cannot say: `self.value` is what is about to
  be submitted, and `false` refuses it.
- **An answer that is refused** keeps the question open. The lengths are checked first, then
  `pattern` or `enum`, then `valid`, and the view says which one refused it, so that the host can
  tell the player.
- **Line breaks** and control characters are refused.

These limit what can be answered at all. They are not for telling a right answer from a wrong one:
to let the player get a riddle wrong, take any text and look at it in a later line's `if`. And when
the player is to see the answers and pick one, that is a `choice`.

### Host

`View::Input`, `Action::Submit(text)`, and `Input::Submit(text)` in the player. `accept_input` of
`bevy-diavolo` gives nothing for it, since only the host has the text. Its keyboard bindings must
not take Space and Enter from the field meanwhile.

## `imports`

```yaml
# intro.dialogue.yml
imports:
  shop: ./common/shop.dialogue.yml
params:
  gold: mut integer
nodes:
  main:
  - id: bought
    call: shop.buy
    args:
      gold: gold
  - eval: gold -= lines.bought.returned
```

- **A top-level key, not a line**: which files a dialogue needs is then known when it is read, and
  so are their nodes and params. Nothing is loaded in the middle of a dialogue.
- **`call: <name>.<node>`** calls a node of the file. `.` cannot be in a node name, so nothing
  written today changes meaning. `goto` stays within a node.
- **Every node can be called, `main` too**. An imported file is a whole dialogue, which can
  be played and checked alone.
- **Isolated**: an imported node sees its own `params`, `lines` and `types`, and nothing of the caller's.
  What it needs is given as `args`, and what it decides comes back with `return`. A file with
  top-level `params` therefore cannot be imported, which is an error when it is read. Nor can an
  imported node change the importing file's `mut` params.
- **Actors are shared**: `owner: 1` is the same actor in both files. The imported file's
  `actor.count` must not be above the importing one's.
- **Events are shared**: an imported file declares those it sends. The host sees the declarations of all
  files, and two with one name must be the same.
- **Imported files can import others**, by paths relative to themselves. A cycle is an error.
- **Paths** are relative, with `/`, and need the extension. How one is read is up to the host.

### Host

The crates do not read files themselves, and still do not:

- `diavolo-dialogue`: `Dialogue::from_yaml` refuses a file with `imports`.
  `Dialogue::load(path, read)` calls `read` for each file, and names the file in every error.
- `diavolo-player`: `RawDialogueData` also takes the imported files, by path.
- `bevy-diavolo`: the loader loads them as dependencies of the asset.
- `diavolo play` reads them from disk.

## Order of work

1. `event`: the most use, and `returns` settles how a dialogue waits for the host.
2. `input`: waits in the same way, for the player.
3. `imports`: needs nothing of the others but the rule for `events`, and changes loading in every
   crate.

## Decided

- **Events must be declared.** It costs a few lines per file, and finds mistakes early.
- **An imported node cannot change the importing file's `mut` params.** A shop returns what the
  caller then subtracts. Letting `imports` map params could be added later without breaking files.
- **The answer to an `input` is always a string.**
- **`imports`, not `uses`**: the file is named at the top and its nodes called by that name, as
  imports are in most languages. `uses` suggests GitHub Actions' key, which runs what it names. It
  is also a plural noun, like `types`, `params`, `events` and `nodes`.
