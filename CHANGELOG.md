# Changelog

What changes for users of the diavolo crates, which share one version. The format is
[Keep a Changelog](https://keepachangelog.com/). How entries are written, and what must have
one, is in [CONTRIBUTING.md](CONTRIBUTING.md#changelog).

## Unreleased

### Added

- `diavolo-dialogue`: `emit` and `await` lines, which send an event to the game and go on, or
  wait until it is done and gives its result. The events are declared under the new top-level
  key `events`. See
  [Events](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#events).
- `diavolo-dialogue`: `options.data` of a message, the game's own data about it, such as the
  voice to play. See
  [Data for the host](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#data-for-the-host).
- `diavolo`: `MessageView::data`, which gives it to the game.
- `diavolo-dialogue`: `input` lines, which ask the player for a text and can limit it by
  length, a regular expression and an expression. See
  [`input`](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#input).
- `diavolo-dialogue`: `wait` lines, after which the dialogue goes on by itself once some seconds
  have passed. See
  [`wait`](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#wait).
- `diavolo`: `View::Wait` and `Rejection::Waiting`, for these lines.
- `diavolo-dialogue`: tags in texts: `<em>` for emphasis, of a kind declared under the new
  top-level key `emphases` with `<em kind=...>`, `<ruby reading=...>` for how words are
  read, and `<pause seconds=...>` for a pause in a message. See
  [Tags](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#tags).
- `diavolo`: `MarkedText`, which gives a text's emphasis and readings, from `marked_text` of
  `MessageView`, `ChoiceItem` and `SelectionItem`, and from `ConfirmResponses`.
- `diavolo-player`: `SelectableList::marked_texts`, and `marked_text` of its items.
- `diavolo-tester`: emphasis is shown in bold, and a reading in parentheses after its words.
- `diavolo-dialogue`: `imports`, with which a dialogue calls the nodes of other files and uses
  the events and types they declare, and declaration files (`.dialogue.d.yml`), which only
  declare those for dialogues to share. `Dialogue::load` reads a dialogue with its files. See
  [Imports](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#imports).
- `diavolo-dialogue`: `options.items` of a `choice`, with which an item is shown only `if` a
  condition is met, or shown but not `enabled`. Items from an expression can have `enabled`
  too. See
  [Conditions of items](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#conditions-of-items).
- `diavolo`: `ChoiceItem::is_enabled` and `Rejection::DisabledChoice`, for these items.
- `diavolo-player`: `SelectableList::is_enabled` and `ChoiceItem::is_enabled`, for a host to
  gray out the items that cannot be selected. The cursor passes over them.
- `diavolo-dialogue`: `options.call` of a `choice`, and `call` of its items, which call a node
  over which the choice stays, for menus. The player comes back to it when the node ends or by
  canceling. See
  [Menus](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#menus).
- `diavolo`: `Action::Cancel`, `Runner::layers`, `Runner::can_cancel` and
  `Rejection::NothingToCancel`, for these choices.
- `diavolo-player`: `Input::Cancel`, `Player::layers` and `Player::can_cancel`.
- `bevy-diavolo`: `DialogueView::layers`, `DialogueView::can_cancel` and
  `DialogueBindings::cancel`, `Esc` and the gamepad's east button by default.
- `diavolo-cli`: in `diavolo play`, `Backspace` goes back to the last open choice.
- `diavolo-dialogue`: `Declarations`, a declaration file, `Dialogue::all_events`, the events of
  a dialogue and of all it imports, and `DECLARATIONS_JSON_SCHEMA`.
- `diavolo-player`: `RawDialogueData::path` and `RawDialogueData::imported_files`.
- `bevy-diavolo`: the files a dialogue asset imports are loaded with it.
- `diavolo-cli`: `diavolo play` reads the files a dialogue imports, and `diavolo schema
  --declarations` prints the JSON Schema of declaration files.
- `diavolo`: `View::Input` and `Action::Submit`, for these lines.
- `diavolo-player`: `Input::Submit`.
- `bevy-diavolo`: `DialogueView::takes_text`. The key bindings do nothing while it is `true`.
- `diavolo-cli`: `diavolo play` takes the answers to `input` lines.
- `diavolo`: `Output::Event`, `Action::Complete` and `View::Await`, for these events.
- `diavolo-player`: `PlayerEvent::Event` and `Player::complete_event`.
- `bevy-diavolo`: the `DialogueEvent` message and `DialogueCommand::CompleteEvent`.
- `diavolo-cli`: `diavolo play` shows events in its log, and lets you complete the ones a
  dialogue waits for. `Esc` quits, as `q` does.
- `face-tag`: a new crate, with the facial expressions of characters as an enum, `FaceTag`, named
  as Danbooru's tags. It gives the category of each and the closest others to show instead, and
  can be used without diavolo.
- `diavolo`: `View::face_tag`, the speaker's facial expression. `diavolo-player` and
  `bevy-diavolo` have `FaceTag` too.
- `diavolo-dialogue`: `set` lines, which give `mut` params, or keys and fields in them, new
  values, all at once or none. See
  [`set`](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#set).
- `diavolo-dialogue`: `compute` lines, which evaluate an expression once and keep its value as
  `lines.<id>.value`. See
  [`compute`](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#compute).
- `diavolo`: `RunError::SetType` and `RunError::SetInMissing`, for a `set` that fails.
- A seed for the random numbers of a dialogue, to play it the same way again:
  `DialogueCtxBuilder::seed` and `Runner::seed` of `diavolo`, `RawDialogueData::seed` and
  `Player::seed` of `diavolo-player`, `AssetDialogueData::seed` of `bevy-diavolo`, and
  `diavolo play --seed`.
- `diavolo`: a running dialogue can be saved and gone on with later: `Runner::save` gives it as a
  `SavedDialogue`, for the game's own save file, and `Runner::resume` goes on from it.
  `Runner::pending_events` lists the events not completed yet. See
  [Saving](https://github.com/diavolo-org/diavolo/blob/main/crates/diavolo/README.md#saving).
- `diavolo-player`: `Player::save` and `Player::resume`, which send the events not completed yet
  again. See
  [Saving](https://github.com/diavolo-org/diavolo/blob/main/crates/player/README.md#saving).
- `bevy-diavolo`: `DialogueCommand::Save`, `DialogueCommand::Resume` and
  `DialogueCommand::ResumeAsset`, and the `DialogueSaved` message.
- `diavolo-dialogue`: `Node::mutates`, `Dialogue::changed_by` and `JsExpression::for_compute`.

### Changed

- `diavolo-dialogue`: breaking, also for dialogue files: a message's `options.face_tag` replaces
  `options.emotion`. It takes only the names of
  [`face-tag`](https://github.com/diavolo-org/diavolo/blob/main/crates/face-tag/README.md#the-names),
  so rename the key, and choose one of those for each value. `MessageOptions::face_tag` replaces
  `MessageOptions::emotion`.
- `diavolo-dialogue`: breaking: JavaScript in a dialogue can only be expressions that change
  nothing. Assignments, `++`, `--`, `delete`, functions with a body of statements and classes
  are errors when a dialogue is parsed, in `${...}` too.
- `diavolo-dialogue`: breaking, also for dialogue files: a node other than `main` has to name in
  `mutates` the `mut` params that it, or a node it calls, changes. Write
  `buy: { mutates: [gold], lines: [...] }`, and the same on the nodes that call `buy`. See
  [What a node changes](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#what-a-node-changes).
  `Node::new` takes these names and `Node::into_parts` gives them.
- `diavolo-dialogue`: breaking, also for dialogue files: only a `compute` line can use
  `Math.random()` and `realtime`. Compute the value in a line before, and read it as
  `lines.<id>.value`.
- `diavolo`: breaking, also for dialogue files: what `lines` tells of a line, such as `selected`
  or `value`, is of the current call of the node only, and `undefined` until that call visits the
  line. It was that of an earlier call. `visited` and `visited_count` still count every call.
  Return what the next call needs, or keep it in a `mut` param.
- `diavolo`: breaking: the global object and the built-in objects of JavaScript are frozen, so no
  expression can change what another one reads (`Object.assign(Math, ...)`).
- `diavolo`: breaking: the value of a `return` has to be data, as that of a `compute`, and is a
  frozen copy. A function, a `Date` or a `Map` is an error.
- `diavolo`: breaking: expressions read frozen copies of the values of `mut` params too.
  An object read from one no longer shows the values the param gets later.
- `diavolo`: breaking: `eval()` and `Function()` throw in JavaScript.
- `diavolo`: breaking: `Runner::take_outputs` replaces `Runner::take_arg_changes`. It returns
  the changes to args as `Output::ArgsChanged`, in order with the events.
- Breaking for code that matches every variant: `LineType`, `LineKind`, `DialogueLocation` and
  `ValidationErrorKind` of `diavolo-dialogue`, `View` and `Action` of `diavolo`, `PlayerEvent`,
  `Input` and `Error` of `diavolo-player`, and `DialogueCommand` of `bevy-diavolo` have new ones.
  `DialogueParts` has new fields, `events`, `emphases` and `imports`, `ChoiceOptions` has
  `items` and `call`, and `MessageOptions` has `data`. `DialogueView` of `bevy-diavolo` has
  `layers` and `can_cancel`, and `DialogueBindings` has `cancel`.
- `diavolo-dialogue`: breaking: `LineType::Choice` holds a `Box`, as `LineType::Selection` does.
- `diavolo-dialogue`: breaking: `CallTarget::Node` and `ParamType::Record` hold a `Qualified`
  name, which may be of an import, and so do errors about a called node or a record type.
- `diavolo`: breaking: `RunError::CallTarget` and the errors about the args of a call hold a
  `Qualified` name, and `RunError::NeverWaits` and `RunError::GotoTarget` a `file`.
- `diavolo-dialogue`: breaking: a `<` or `</` before an ASCII letter begins a tag in a message, an
  item of a choice or a selection and a confirm's response. Write `\<` where it is a character.
  `Message::texts`, `ConfirmResponse` and `ChoiceTexts` hold `Texts<Markup>`.
- `diavolo-player`: breaking: `yes` and `no` of `ConfirmList` are `MarkedText`s.
- `diavolo`: breaking: `Runner::advance_time` returns a `Result`, as it runs the lines after a
  `wait` line that ends. Handle its error as that of `Runner::dispatch`, and call
  `Runner::take_outputs` after it too.
- `diavolo-player`: breaking: `Error::Parse` holds a `LoadDialogueError`, which names the file.
- `RawDialogueData` of `diavolo-player`, and `DialogueAsset` and `AssetDialogueData` of
  `bevy-diavolo` have new fields,
  which breaks code that lists them all.
- `diavolo-player`: a dialogue that fails sends the changes to args made before the failing
  line, before `Ended`.

### Removed

- `diavolo-dialogue`: breaking: `eval` lines, with `LineType::Eval` and `JsScript`. Change
  params with `set` (`eval: gold -= 30` is `set: { gold: gold - 30 }`), and keep a value with
  `compute`. A variable a script made becomes a `mut` param or the value of a `compute` line.
- `diavolo`: breaking: `Float16Array`, `Math.f16round`, `Math.sumPrecise` and `DataView`'s
  `getFloat16` and `setFloat16` in expressions, for a smaller build. Add numbers up with
  `reduce`: `prices.reduce((sum, price) => sum + price, 0)`.

### Fixed

- `diavolo-dialogue`: a line's `options` may be written before its `message` or `confirm` also
  when they hold `kind`, which was an error.
- `diavolo`: `self.entered_count` and `self.entered_count_in_call` in the `options.valid` of a
  `selection` were one too many. They are now the same as in the line's texts.
- `diavolo`: a `Runner` whose dialogue kept a list or an object with `compute` or `return` was
  never freed.
- `diavolo`: a `Runner` kept all of every visit to every line, so a dialogue that went on for long
  took more and more memory. It now keeps the latest visit by each call that still runs, and
  counts the rest.

## 0.0.1 - 2026-12-27

The first release, for trying diavolo out. Any 0.0.x may break the Rust API and the dialogue
format.

### Added

- `diavolo-dialogue`: reads and checks dialogue files, and has their JSON Schema. The
  [format version](https://github.com/diavolo-org/diavolo/blob/main/crates/dialogue/README.md#format-version)
  is `0.0`, a draft that changes without a new number.
- `diavolo`: the low-level engine, which runs dialogues and evaluates their JavaScript.
- `diavolo-player`: plays dialogues in a game or app.
- `bevy-diavolo`: a plugin that plays dialogues in Bevy 0.20.
- `diavolo-cli`: the `diavolo` command, which plays dialogue files in a terminal and prints
  their JSON Schema.
- `diavolo-tester`: the terminal UI of `diavolo-cli`.
