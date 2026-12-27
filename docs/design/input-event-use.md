# Design: input, events, and nodes of other files

Status: draft, nothing here is implemented. Once it is, the
[format's description](../../crates/dialogue/README.md) takes over and this file is removed.

| Addition | For | Written as |
|---|---|---|
| [`emit` and `await`](#emit-and-await) | Asking the game to do something, and waiting for it or not | two lines, and a top-level `events` |
| [`input`](#input) | Asking the player for a text | a line |
| [`imports`](#imports) | Calling nodes of other files, and sharing declarations of events and types | a top-level key, and `<import>.<name>` |

All three only add to the format: files without them read as before.

## `emit` and `await`

```yaml
events:
  walk_to:
    params:
      place: string
  start_battle:
    params:
      enemy: string
    result: string
nodes:
  main:
  - emit: walk_to            # sent, and on to the next line
    args:
      place: '"door"'
  - message: Come with me.
  - await: walk_to           # sent, and waits until the game has done it
    args:
      place: '"garden"'
  - id: battle
    await: start_battle      # sent, and waits for its result
    args:
      enemy: '"slime"'
  - if: lines.battle.result === "win"
    message: You won!
```

### Declaring events

`events` lists every event a dialogue sends, so that a misspelled name or arg is an error when the
file is read, and a host can check that it handles them all.

- **Names** follow the rule for names. As an event asks the game to do something, name it so:
  `start_battle`, not `battle_started`, which `await` would seem to wait for without sending it.
- **`params`** is as a node's: the same types, never `mut`. It may be left out.
- **`result`** is the type of what the game gives back, as a function's return type is. It is left
  out when there is nothing to give.

The declaration says what an event is, and nothing of whether a dialogue waits for it: that is up to
each line that sends it.

### The lines

Both send any event. What comes after differs:

| Line | Event without `result` | Event with `result` |
|---|---|---|
| `emit` | goes on at once | goes on at once, whatever the result will be |
| `await` | waits until it is done | waits for the result |

- **The value** is a declared name, or that of an [imported](#imports) file
  (`game.shake_screen`), and not a template. `args` is as a `call`'s.
- **While it waits**, the view is one of its own (`View::Await`), without the message shown before:
  a host that wants to keep that on screen does so itself. The dialogue's time goes on, and the
  player's inputs are rejected.
- **There is no time limit**: a dialogue cannot know how long a battle takes. A host that never
  completes the event leaves the dialogue waiting, until it is stopped.
- **Skipping and fast-forward** do not drop events.

#### What later lines can read

Both lines have the same properties, which are those of the event the line sent last:

| Property | Before it is completed | Once it is |
|---|---|---|
| `lines.<id>.args` | what was sent | the same |
| `lines.<id>.completed` | `false` | `true` |
| `lines.<id>.completed_at` | `undefined` | when, a `Temporal.Instant` |
| `lines.<id>.result` | an error | the result, or `undefined` for an event without one |

A line that has not sent anything yet has `completed` `false` and the others `undefined`.

So a dialogue can go on while the game does what it was asked, and look at how far it is:

```yaml
- id: walk
  emit: walk_to
  args:
    place: '"garden"'
- message: Nice weather today.
- if: '!lines.walk.completed'
  message: Hey, wait for me!
```

- **Reading `result` too early is an error**, which says to use `await` or to look at `completed`
  first, rather than an `undefined` that goes unnoticed. It can only happen after an `emit`: an
  `await` is completed before the next line runs.
- **`completed` is read when a line runs**, like everything else: a message being shown does not
  change when the event is completed.
- **It is not a way to wait**: a `goto` that loops until it is `true` never lets the host complete
  the event, and is stopped as any loop without a line that waits.
- **It stays `false` when the host never completes the event.** A host that ignores what is only
  emitted works, but not with dialogues that look at `completed`.

A `mut` param stays the way to share state. An event is for what happens once, or has a result.

### Why there is a line that waits

Lines that do not wait run at once, up to the next that does. After an `emit`, an `if` that depends
on the battle would be evaluated before the battle starts, and the host cannot prevent it by
pausing the dialogue's time.

Neither is the default, as there are two lines to choose from. Most events (a sound, a shaking
screen, an achievement) need no answer, and the line shows which do.

### Host

Each event sent has an id, unique for as long as the player lives. The host completes an event by
its id once it has done what was asked, whether the dialogue waits for it or not. For an awaited
event the dialogue goes on; for an emitted one the completion is recorded, for `completed`, and
nothing else changes.

A completion is rejected, which changes nothing, when its id is not the last a line has sent, is
completed already, or is of a dialogue that has ended. Without ids, the late completion of one
`walk_to` would end the wait for the next.

A result that is missing, not declared or of the wrong type is rejected too, and the event stays
uncompleted.

| Crate | Sent | Completed |
|---|---|---|
| `diavolo` | `Runner::take_events` | `Action::Complete { id, result }` |
| `diavolo-player` | `PlayerEvent::Event { id, name, args, awaited }` | `Input::Complete { id, result }` |
| `bevy-diavolo` | a `DialogueEvent` message | `DialogueCommand::Input` |

Events and changes of args must reach the host in the order they happen. `ArgsChanged` now gathers
every change of one input, so the changes made before an event have to be sent before it.

`diavolo play` shows events in its log. For one that is awaited, it asks for the result, or for a
key when there is none.

## `input`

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

- **The value** is the question, a message as `confirm`'s is, with `owner` and `options.message`. It
  may be written per language, as any text.
- **The answer** is a string, read as `lines.<id>.value`. Numbers are for `selection`, which knows
  their range; others can be converted (`Number(lines.age.value)`).
- **The host edits the text**, with its own text field and input method, and submits the whole.
  The runner does not see it before that.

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
| `valid` | none | A JavaScript expression, as a selection's. |

`initial`, `hint` and each of `suggestions` are texts as any other: per language, and with `${...}`,
evaluated when the line is reached.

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

A suggestion the player picks is an answer as if typed: it is checked in the same way, and
`lines.<id>.value` is its text in the language shown. When later lines have to tell which one was
picked, use a `choice`, whose keys are the same in every language.

### Checking an answer

A submitted answer goes through these steps, and the first that fails refuses it:

1. **Characters**: line breaks, other control characters and bidirectional controls are refused.
2. **Clean up**: it is normalized, then trimmed. All later steps, and `lines.<id>.value`, see the
   result.
   - `nfc` makes characters that look the same be the same, however they were typed.
   - `nfkc` also makes full-width letters and digits half-width, as Japanese input methods
     type them, and half-width kana full-width. It changes other characters too (a circled 1
     becomes `1`), so it is for codes and numbers, not for names.
3. **Length**: `min_length`, then `max_length`. As `min_length` is 1, an empty answer is refused,
   and with `trim` a blank one. With `min_length: 0` the question may be left unanswered: an empty
   answer then skips the next step.
4. **`pattern`**: a JavaScript regular expression with the `v` flag, matched against the whole
   answer as HTML's `pattern` is: `'[0-9]{4}'` takes four digits and nothing around them. `\p{L}`
   is a letter of any language, and `(?i:yes|no)` ignores case.
5. **`valid`**, for what the others cannot say, such as a comparison with a param. `self.value` is
   the answer. `false` refuses it, `true` takes it, and any other value is an error.

A refused answer changes nothing in the dialogue, and the question stays open. The view says why it
was refused (`TooShort`, `TooLong`, `Pattern`, `Valid` or `Characters`) until the next
submission. The host words that itself, or shows `hint`.

Steps 1 to 4 run no script of the dialogue. The host can ask for them at any time, without
submitting (`Runner::check_input`), e.g. to disable a button while the player types. It should not
stop the player from typing what fails: an input method's unfinished text often does.

These limit what can be answered at all. They are not for telling a right answer from a wrong one:
to let the player get a riddle wrong, take any text and look at it in a later line's `if`. And when
the player is to see the answers and pick one, that is a `choice`.

When the file is read, these are errors:

- a `pattern` with a syntax error, by itself and not only once it is made to match the whole
- an empty `suggestions`
- `min_length` above `max_length`, or a `max_length` of 0

### Keyboard

`keyboard` says which on-screen keyboard suits the answer. The names are those of HTML's
[`inputmode`](https://developer.mozilla.org/docs/Web/HTML/Global_attributes/inputmode), so that a
web host can pass them on, and each has a counterpart on iOS and Android:

| `keyboard` | For |
|---|---|
| `text` | Anything: the usual keyboard of the player's language |
| `numeric` | Digits, such as a code |
| `decimal` | Numbers with a decimal separator, which is `,` in some languages |
| `tel` | Digits, `*` and `#` |
| `email` | Text with `@` at hand |
| `url` | Text with `/` and `.` at hand |

- **It is a hint, and checks nothing**: the player may have a real keyboard, or paste. What is
  taken is up to `pattern`. Neither is the keyboard guessed from `pattern`.
- **A host may ignore it**, as a terminal does.
- `numeric` often has no minus sign: use `text` when an answer may be negative.
- `inputmode`'s `search` and `none` are left out: one is about the key that submits, the other
  about a host that draws its own keyboard.

### Host

- `diavolo`: `View::Input`, which has the options a host needs, `Action::Submit(text)`, and
  `Runner::check_input(text)`.
- `diavolo-player`: `Input::Submit(text)`.
- `bevy-diavolo`: `accept_input` gives nothing for it, since only the host has the text. Its
  keyboard bindings must not take Space and Enter from the field meanwhile.
- A field's own limit, such as HTML's `maxlength`, often counts in another unit than
  `max_length`, so a host should use `check_input` rather than hand the number on.

### Left out for now

Each can be added later without breaking files:

- several lines of text
- turning automatic capitals and corrections on or off, as HTML's `autocapitalize` and
  `autocorrect`: a host had better leave them off, since names and passwords of a story are often
  no words of the language
- what the key that submits says, as HTML's `enterkeyhint`
- a list of the only answers taken (`enum`): a `choice` shows them, and `pattern: 'north|south'`
  takes no others
- hiding what is typed, as for a password: answers can end up in logs, so a dialogue should not ask
  for secrets
- a message of the file's own for each reason an answer is refused: `hint` has to do for all

## `imports`

Calls nodes of other files, and shares declarations of events and types between files.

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
      strength: '0.5'
  - id: bought
    call: shop.buy
    args:
      gold: gold
  - eval: gold -= lines.bought.returned
```

- **A top-level key, not a line**: which files a dialogue needs is then known when it is read, and
  so is what they declare. Nothing is loaded in the middle of a dialogue.
- **`<import>.<name>`** is a node in `call`, an event in `emit` and `await`, and a record type
  wherever a type is written. `.` cannot be in a name, so nothing written today changes meaning.
  `goto` stays within a node.
- **Only what a file declares itself** can be reached through it, not what it imports: a file that
  needs `game.Quest` imports `game`.
- **Imported files can import others**, by paths relative to themselves. A cycle is an error.
- **Paths** are relative, with `/`, and need the extension. How one is read is up to the host.

### Nodes

- **Every node can be called, `main` too**. An imported dialogue file is a whole dialogue, which can
  be played and checked alone.
- **Isolated**: an imported node sees its own `params`, `lines` and `types`, and nothing of the
  caller's. What it needs is given as `args`, and what it decides comes back with `return`. Nor can
  it change the importing file's `mut` params.
- **A dialogue file with top-level `params` cannot be imported**, which is an error when it is read:
  nobody would give them their values.
- **Actors are shared**: `owner: 1` is the same actor in both files. The imported file's
  `actor.count` must not be above the importing one's.

### Events

The host sees an event by the name it is declared with (`shake_screen`), whatever the import is
called in each file. Events of one name declared in several files must therefore be the same, once
their types are resolved. The host can list the events of a dialogue and of all it imports.

### Declaration files

A file that only declares, as TypeScript's `.d.ts` files do. It is named `<name>.dialogue.d.yml`:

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
```

- **It has** `types`, `events` and `imports`, each optional, besides `$schema`, `version` and
  `name`. Any other key (`nodes`, `params`, `actor`) is an error.
- **It imports only other declaration files**: declarations do not depend on a dialogue.
- **It cannot be played**, and says so when it is tried. A dialogue file still needs `nodes.main`.
- **It has a JSON Schema of its own**, which an editor picks by the file name. `*.dialogue.yml` does
  not match `game.dialogue.d.yml`, so the two are not mistaken for each other.
- **The parser does not look at the name**, as for dialogue files: an imported file without `nodes`
  is read as a declaration file.

It is for what several dialogues share. An event or type of one dialogue is declared in that
dialogue, and can still be imported from there.

### Host

The crates do not read files themselves, and still do not:

- `diavolo-dialogue`: `Dialogue::from_yaml` refuses a file with `imports`.
  `Dialogue::load(path, read)` calls `read` for each file, and names the file in every error.
  `Declarations` is a declaration file, for a game that checks its events against one.
- `diavolo-player`: `RawDialogueData` also takes the imported files, by path.
- `bevy-diavolo`: the loader loads them as dependencies of the asset, `.dialogue.d.yml` included.
- `diavolo play` reads them from disk, and `diavolo schema --declarations` prints the other schema.

## Order of work

1. `emit` and `await`: the most use, and `await` settles how a dialogue waits for the host.
2. `input`: waits in the same way, for the player.
3. `imports`: needs nothing of the others but the rule for `events`, and changes loading in every
   crate.

## Decided

- **Events must be declared.** It finds mistakes early. Files that send the same events import one
  declaration instead of each repeating it.
- **Declaration files are a kind of their own**, rather than dialogue files without `nodes`: a
  dialogue file can then always be played, and one that lacks `main` is still a mistake. The name
  follows TypeScript's `.d.ts`.
- **An imported event is written with its import's name**, so that the line shows where it is
  declared, and importing another file cannot make two names clash.
- **The lines are `emit` and `await`, not `event`**: lines that do something are verbs, as `eval`,
  `goto` and `call` are, and they are not mistaken for the top-level `events`.
- **Two lines, rather than one with a `wait` option**: the line shows whether it waits, there is no
  default to remember, and one event can be sent either way.
- **`result`, not `returns`**: `return` is what a node does. The game gives a result, which is a
  noun as `params` is, and has the same name where it is declared and where it is read.
- **Any event can be sent by either line, with a `result` or not**, as a function can be called
  without using what it returns: a story may go on whoever wins a game. So `result` is an ordinary
  optional key, and events need not be declared in two lists, of those with a result and those
  without.
- **An `emit` can be looked at later** (`completed`), and its `result` read once it is there. The
  host completes every event anyway. The name goes with `returned` and `selected`, pairs with
  `completed_at`, and is what the host's `Complete` does.
- **Waiting for an event sent by an earlier `emit`** is left out for now. `await` can get another
  form for it later.
- **An imported node cannot change the importing file's `mut` params.** A shop returns what the
  caller then subtracts. Letting `imports` map params could be added later without breaking files.
- **The answer to an `input` is always a string.**
- **`imports`, not `uses`**: the file is named at the top and its nodes called by that name, as
  imports are in most languages. `uses` suggests GitHub Actions' key, which runs what it names. It
  is also a plural noun, like `types`, `params`, `events` and `nodes`.
- **An answer is required by default** (`min_length: 1`), and **trimmed by default**, so a blank one
  is refused too.
- **`normalize: nfkc` is asked for by the file**, not implied by `keyboard: numeric`: it changes
  more than digits.
- **`pattern`, although `valid` could do the same**: it is checked when the file is read, can be
  tried before submitting, and tells the host what was wrong.
