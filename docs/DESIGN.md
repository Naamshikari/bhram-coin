# Visual direction: the life of one note

Idea: money that behaves like matter. BHRAM is shown as a physical object under light, never as a chart, card grid or glowing network of dots. One continuous scene carries the site and lives on in the apps.

Material, taken from the owner's emblem
- Void #000000, the only background. Bronze in light #D9B679, bronze in shade #6B4E2A, oxblood enamel #6A1A1E, bone white #F2EEE6, ash #8C877E.
- The coin is real relief: depth from the emblem, lit in real time, with weight and inertia. Hood empty, never eyes.
- Colour only ever appears as light on material. No gradients as decoration, no glass, no neon.

Type: Mona Sans variable. Display uses its widest cut at heavy weight, large and quiet; text uses the normal width. Tabular figures for money. Sentence case.

The scene, one note's life, driven by the reader's scroll and touch
1. Held: the coin, close enough to see tool marks, turns with the hand.
2. Given: it leaves one hand; its past peels off behind it as a train of leaves.
3. Judged: seven points of light, five must strike it. The fifth is the loudest moment on the page.
4. Folded: the train of leaves folds into one small bronze square that sits in the coin's edge.
5. Dark: every light of the network goes out. Two phones, a ring of light between them measures the distance. The payment still works.
6. Copied: the coin splits in two; brought together, the two halves show the thief's mark. A copy names its maker.
7. Built on: BHRAM Script as engraved text that becomes an object.
8. Final: the coin at rest in another hand.

Apps: the same coin and light, calm. The balance is an object with weight; sending is a hand-over; five strikes confirm; privacy darkens the coin. Everyday work is faster than the animation, always. Dense screens (network, history) are instruments with exact figures and no cards.

Floor: 60 fps on a normal laptop and a recent phone, still pictures for reduced motion and no WebGL, readable without scripts, keyboard and screen reader complete, under 1.5 MB before the first picture.

## Owner's decisions, 22 Dec, 03:22 (they override the text above)
- First scene: B. The coin arrives like a coin toss, spinning, shows its face, comes to rest on its edge.
- Not bronze. The metal must feel like nothing on this earth, antimatter-like, or like one of the rarest metals (osmium, rhodium, bismuth crystal as references). The palette follows the metal.
- The coin is modelled anew, cleanly, not derived from the AI-made picture, whose muddled details caused the mess. Same figure, same pose, same order of parts; every symbol readable, deliberate, perfect up close.
- Symbols of the mysteries of earth and universe: atom, pyramids of Giza, pyramid with the eye (the only eye; the hood stays empty), and others of that kind.
- On scroll the rings turn: one clockwise, the next counter-clockwise; the figure stands still.

## Desktop app, after the owner's answer of 22 Dec (branch gui)
- Theme: black, the painted coin's aged gold, its dark brown patina, and the deep red of its enamel. No blue, no Egyptian numerals.
- Names: Core, Send, Receive, Ledger, Shielded, Offline, Zones, Limits, Vault, Contracts, Staking, Nodes, Settings. Money words (Send 40 BHRAM, Fee, Total, warnings, 24 words) stay plain.
- One family of emblems (`ui/src/emblem.ts`): a line drawing at 20 px in the menu, the same device struck as a medal at the top of its page.
- Figures drawn as architecture (`ui/src/figures.ts`): a pillar for each keeper or each day of a recovery, a ring of stones for a zone's validators, a column whose drums are the stakes. Every line stands for a number the network gave.
- App icons (`scripts/icons.py`): the coin from 128 px up, the mark below that.
- Pictures move only on real entries (`ui/src/live.ts`). What was not reported is not drawn. Words such as Sent never wait for a picture; entries that arrive together are shown in their real order, and "Play slowly" repeats them at their real proportions.
- Where the entries come from: Tauri commands `live_steps {payment}` and `live_pulse {}` for the list so far, events `step {payment, step}` and `pulse` for each new one. Without them every screen still works and shows only the payment's own state.
- `ui/src/recorded.ts` is one recorded run of seven validators, used by previews only.
