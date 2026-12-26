# Deepdive

An AI model that sees your Windows screen and uses mouse and keyboard for you. You type or say what you want, and it does it in the programs you already have.

Deepdive is one small file for Windows 10 and 11. There is no installer. Put `Deepdive.exe` in a folder of its own and start it. Its settings are stored next to it, so it also runs from a USB stick.

Website: https://machdock.github.io/deepdive/

> Deepdive controls your real mouse and keyboard. Read the part about safety before you use it.

## Choose who answers

A switch in the window selects the model. Deepdive brings no model of its own.

| Choice | What you need |
| --- | --- |
| Claude | [Claude Code](https://claude.com/claude-code) installed and signed in. Deepdive uses that sign-in. |
| OpenAI | Your own API key and the name of a model. |
| Gemini | Your own API key from Google AI Studio. Gemini Live also listens and talks. |
| OpenRouter | Your own API key and the name of a model. |
| Local | A server on your PC that speaks the OpenAI chat format, such as Ollama or LM Studio. Nothing leaves your PC. |

For OpenAI, OpenRouter and Local you type the model name yourself, exactly as the provider writes it. The model must be able to see pictures and to call tools. How well the clicks hit depends a lot on the model. Local expects `http://localhost:11434/v1`; type another address into the model field to change it.

Using a provider costs what that provider charges. Your texts and pictures of your screen go to the provider you chose.

## Safety

- **Stop at any time:** move the mouse, press Esc twice, click the black button, or say "Stopp" in talk mode.
- **Ask first:** Deepdive asks before it controls a program for the first time. "Full access" turns that question off.
- **Some things stay closed:** password managers, and every program on your own list, are never read or controlled. Their windows are blacked out before a screenshot leaves the PC. Your list is the file `deepdive_private.txt` next to the program, one program per line (`name`, `name.exe` or a whole path).
- **Questions before risky steps:** the model is told to ask before sending, deleting, buying, publishing, installing or signing in. Answer with the buttons or with F9 and F10. A model can still make mistakes, so watch what it does.
- **Keys:** API keys are encrypted by Windows (DPAPI) for your user on your PC. If you run Deepdive from a USB stick, a second copy is stored on the stick that is only scrambled, so that it works on other PCs. Whoever holds the stick can read that copy.
- Games with anti-cheat software are refused.

## Languages

The menu is in German, English, French, Spanish, Italian and Portuguese. Deepdive starts in the language of Windows; the small button at the top of the window changes it.

## Talking

- With **Gemini**, talk mode sends the microphone to Google and understands many languages.
- With the other choices, talk mode runs on your PC and understands **German only**. It needs the folder `deepdive_speech` next to the program, which is not part of this repository.
- **Live subtitles** translate what a video or a call plays on your PC. They need a Gemini key.

## Keys on the keyboard

| Keys | What they do |
| --- | --- |
| Ctrl+Alt+G | Open or close the window |
| Ctrl+Alt+M | Microphone on or off |
| Esc Esc | Stop everything |
| F9, F10 | Answer a question with yes or no |

## Build it yourself

You need Rust with the target `x86_64-pc-windows-gnu`. There are no other dependencies.

```
cargo build --release
python tools/icon.py target/release/deepdive.exe Deepdive.exe
```

The second line adds the icon and is optional. `cargo test --release` runs the tests. The texts of the menu are in `tools/words.py`; after a change run `python tools/lang.py`.

## Limits

- Windows only, and only the main screen.
- OpenAI, OpenRouter and Local have so far only been tested against a test server. They have not yet been tested with real keys or real models, so expect rough edges there. Claude and Gemini were tested for real.
- Stopping by moving the mouse and by pressing Esc twice was tested by hand in the build before this one, and not yet again in this release.
- A model can click wrong. Do not let it work unwatched on things that matter.

## License

MIT, see [LICENSE](LICENSE).
