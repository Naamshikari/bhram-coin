# A neighbour carries the payment, and a melody that checks nearness

23 Dec 2026. Payer and payee have no internet; a BHRAM phone near them has. Built: crate `bhram-neighbour` (envelope, payee's check, helper's bounds, purchase, melody) with a simulation of phones. **Not built: the radios, the node's side, the ledger rule in section 4, the helper's fee.** Rules named C1, C3, P3, P4, W1 are those of CHRONOFOLD-VOTE.md. [D] derived or computed, not measured. Phone-relay networks and payments by sound exist already; nothing here is claimed as new. Nobody outside has reviewed it.

## 1. The way of one payment
1. The two phones talk as today (NFC, BLE, UWB, QR). The payer writes the slip to disk, signs, and gives the payee slip, payment and proof.
2. Either of them calls into the room by BLE. Phones that want to help answer. Up to **three** are used at once, each with an envelope sealed afresh.
3. A helper hands the envelope to the **door** named on it: a member's node with a published sealing key. The door opens it, puts the payment to the vote and waits for the count.
4. The answer goes back sealed. The payee checks the count himself. Good: **final**, and nobody had to be believed.
5. No good count in time (12 s public, 30 s private): section 4.

**What travels.** The slip is 1.4 KB, but **the slip alone is not enough**: an honest member packs a private payment only with its proof in hand (S7.2), and that is 293 KB. A public payment is 7.5 KB. The count is about 4.3 KB for each member who voted, the certificate of the record 3.4 KB for each. [D]

| | Up | Down, 7 members | Down, 100 members |
|---|---|---|---|
| Public | 16 KB | 64 KB | 1 MB |
| Private | 320 KB | 64 KB | 1 MB |

These are the padded sizes. BLE between phones carries perhaps 40 to 100 KB/s [not measured here], so a public payment at 7 members takes one to two seconds in the air and a private one 4 to 10. At 100 members the answer alone takes 10 to 25 seconds: then Wi-Fi Direct or Aware is needed, or lighter votes (BETTER.md).

## 2. When may an offline payee believe a count?
He keeps the last record he checked himself: its number, time and id, and the lists of the two epochs after it. The answer brings the newer record as a **page**, with a certificate, and the marks of the spent notes with their paths.
- **A page counts** if a quorum of the list that votes on that block signed it, *and* more than two thirds of a list he already trusts. Then its lists are trusted too, as old as the time written in the page.
- **The payment counts** by C1 or C3 with exactly these pages, and only with votes less than a day from his clock (P3). If the helper holds back the newest record, C3 covers it. If the page shows that the note is held for another payment, the payer has cheated and the payee refuses.
- **How old may the list be: 48 hours.** A member who leaves stays punishable for seven days after the record that lets him go. Take off four days in which a cheated payee can come online and show the false votes, and two clocks that may each be twelve hours wrong: two days are left. After that, those who once voted could sign anything at no cost.
- **Too old:** the phone says "This phone has not seen the network for two days. Go online once, then you can take money here." It accepts no count and no offline note (those want 24 hours anyway). A neighbour cannot repair this. But a phone that meets a helper every two days never gets there, because every page renews the trust.
- Afterwards the payee has the duties of P4. So he also sends "keep my count" to three doors of his own choice, through helpers. Without three answers the app says: be online within four days.

## 3. What the helper learns, and what not
**Not:** who pays, whom, how much, for what, note numbers, whether it became final. Envelope and answer are sealed with X25519 and ML-KEM-768 together. Two envelopes for the same payment have not a byte in common, so two helpers cannot tell that they carried the same one.
**He does learn, said plainly:** that somebody within some ten metres uses BHRAM now, at this place and time; which door; and the size class, so most likely whether it is public or private.
**The door learns** what every member learns from the payment, that it came through a helper, and the helper's internet address unless he uses Tor. It does not learn the place. Who runs a node of his own should use that as his door.

**Nothing fixed in the radio signal.** The call carries a service number that is the same for all BHRAM phones, eight random bytes that are new for every call, door and size class. No wallet address, no phone name. The system changes the Bluetooth address by itself. What remains: the transmitter of a phone can be recognised by laboratory equipment, and a watcher in the room sees who is holding a phone. We cannot repair either.

**A false neighbour** who offers help everywhere in order to watch people gets just the list above. Helpers do not advertise; only the phone that wants to pay calls. So nobody can collect helpers by walking past, and a caller is audible only for the seconds of his payment.

## 4. Silent helpers, lost answers, no double pay
A helper cannot forge; he can be silent or slow, or say "refused". Only a count is believed, so all of these are the same: no answer.

**The hard case: the envelope arrived, the answer did not.** The payment may be final already. So:
- **The payer never signs the notes again** (W1). The app shows "sent, not confirmed"; the notes are blocked until a record decides. The same bytes may be sent again at any time, by either side.
- **The payee has slip, payment and proof himself.** He asks again through any helper, or when he is online. If it was final, he gets his count then.
- The slip lives only **six epochs, about an hour**. After the record of its last epoch it is spent, or named by no record and the notes are free, or held, and the week of CHRONOFOLD-VOTE.md section 6 decides.

**And the offline note?** Handing over an ordinary bonded note now would be paying twice: envelope and note could both be good. So a note given after a slip was signed must be an **"instead" note**. It names the slip, its notes and its last epoch, and the ledger pays it out by this rule:

| What the records say about the slip | The note |
|---|---|
| spent | void; its value goes back to the giver |
| last epoch not over, or the slip is still held | waits |
| over and named by no record; or beaten by a rival; or freed after the week | pays, as today |

*Exactly one of the two is paid.* If the slip ever had a count, the record of that epoch and every later one names it as held or spent (Theorem 1b), so the note is not paid while a count could still come; a count hidden for the whole week is dead by Theorem 3. And if the slip is dead, nothing stands in the note's way. An honest payer's note waits an hour; the settlement of an offline note takes six hours anyway. If the payer signed a rival, the payee waits about a week and then has the note, with the bond behind it.
**Until the ledger has this rule, the app gives no offline note once a slip is signed.** It offers to wait or to try again. The choice of a plain offline note comes before the slip, as today.

## 5. The helper's side
- **Off at first.** He turns it on, and sees what it cost him: envelopes, megabytes. Never while the battery is below 30 % and not charging; mobile data only if he allows it.
- **Bounds:** one envelope at a time; per hour 12 envelopes and 6 MB, per day 60 and 30 MB. The allowance fills up evenly, so a flood in the morning does not take the evening. A flood can thus use up a helper's allowance and no more; then the payment falls back to section 4. A door also counts what each helper brings and refuses rubbish.
- **Fee, only when the count comes back, without telling him who paid.** It must not stand in the payment: with three helpers that would be three different payments on one note. Way: tokens. While online the payer buys tokens at a door, signed blind, so the door cannot recognise them later. He puts one into the envelope. When the count is ready the door takes the token and signs a fresh blind one that the helper sent along; the helper gets it together with the answer. He uses it for his own envelopes one day, or changes a hundred into BHRAM. The door sees "a good token", not whose; the helper sees "I was paid". Limits: a door could cheat about some cents, so tokens are only for small sums, and blind signatures of a practical size are not safe against quantum computers. **Not built, and whether members may owe such small sums is a decision for the owner. Until then helping is free.**

## 6. Over several phones: left out
Every step adds its own seconds, stranger, battery and drop-out, both ways, inside a time limit of half a minute. Three steps win perhaps thirty metres. Where nobody within ten metres has internet, the offline note is the better answer. The envelope would allow it later without a change, because it does not trust the carrier.

## 7. What works on which phone
**Android.** Calling needs the screen on. Helping works in the background with a permanent notice (foreground service), slower when the phone sleeps. Some makers stop such services.
**iPhone** (from [Apple's text](https://developer.apple.com/library/archive/documentation/NetworkingInternetWeb/Conceptual/CoreBluetooth_concepts/CoreBluetoothBackgroundProcessingForIOSApps/PerformingTasksWhileYourAppIsInTheBackground.html) and [an answer of its engineers](https://developer.apple.com/forums/thread/815286), not tried):
- *App in front:* calling and helping both work. Between iPhones and Androids only BLE.
- *Helping in the background:* the system goes on scanning for our service number, but slower; finding a caller may take **minutes**. When woken the app has about **ten seconds**. A public payment may fit, a private one mostly not. So an iPhone in the pocket is luck, not a helper to count on, and the app says so.
- *Calling in the background:* the call goes to a special place that only iPhones looking for it can see. Not used: who pays has the app open.
- *App swiped away:* we expect no help until it is opened again.

## 8. The melody
Each of the two phones plays about 0.4 seconds of notes, and both record both. The rhythm is the same for both ("answered in the same beat"), the pitches are each phone's own. All of it comes from the secret of this one exchange and is never used again; a recording of an old payment fits nothing. The asking phone plays between 2 and 5 kHz, the answering one between 5.5 and 8.5.
Each phone measures in *its own* recording the time between the two melodies and tells the other through the sealed session. The difference of the two times is the way of the sound there and back, so slow software and different clocks do not matter. This way of measuring is known since 2007 ([BeepBeep](https://www.cs.purdue.edu/homes/chunyi/pubs/sensys106-beepbeep.pdf)). **A Microsoft patent on acoustic ranging, [US 7,729,204](https://patents.google.com/patent/US7729204B2), is listed as active until October 2027; somebody who knows patents should look before this is released in the USA.**
- **It only warns.** "Not heard", "farther than two metres" or "does not add up" is shown beside UWB and the compared number. It never blocks.
- **Its limit:** two cheats, one beside each phone, with microphone, radio and loudspeaker can relay the sound itself. Radio is so fast that both victims look near; the test `a_radio_between_two_cheats_looks_near` shows it. It does catch those who only pass on data, or who store the sound and forward it more than some 12 ms late. A partner who lies about his own measurement can also look nearer than he is. UWB is better at both; the melody is for phones without it.
- **No fingerprint of a loudspeaker** is measured, stored or sent, though the idea was mentioned: it would be a mark by which people can be followed, and it can be recorded and played back.
- The microphone is asked for when the person turns the melody on, and opened only for these seconds. The recording stays in memory and is deleted after the measurement.
