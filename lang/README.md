# Translating Locarust

Each language is one JSON file named after its code: `tr.json`, `de.json`, `pt-br.json` (lowercase, 2-5 characters).

1. Copy `en.json` to `<code>.json`.
2. Set `"_name"` to the language's own name (`"Deutsch"`, `"Español"`).
3. Translate the **values**. Never change the keys: the English text on the left is how Locarust finds the sentence.
4. Keep placeholders such as `{name}`, `{version}` and `{error}` exactly as they are; you may move them inside the sentence.
5. Open a pull request.

Leave out what you have not translated yet: missing entries show in English, so a partial file still works. Entries that are the same in every language (`PHP`, `Redis`, `.slw`) can be left out too.

Locarust downloads this folder from GitHub when it starts, so a merged translation reaches users without a new release. It shows up in **Settings → Language** and in the language picker on first start.

`en.json` is generated from the code: `cargo test` rewrites it when a text changes and fails if another language file still holds a key that no longer exists.
