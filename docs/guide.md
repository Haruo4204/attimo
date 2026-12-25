# Guide

[Back to Attimo](../README.md)

## Keeping a clip

1. Open Attimo, then a game. The big number shows how many seconds are held.
2. Press **Alt K**, click **Keep**, or say "clip that".
3. The clip appears under **Clips** and in its game's folder.

The counter then starts again from 0, so the next clip never repeats that moment.

Pick 15, 30, 60 or 120 seconds on the home page. Closing the window doesn't stop
Attimo: it stays next to the clock. Right-click its icon there to pause or quit.

## Updates

When there's a newer version, **Update to** appears on the home page. Click it with
your game closed: Attimo downloads the update, installs it and opens again. Your
settings and clips stay.

## Clips

Open a clip to play it. **Start here** and **End here** choose the part to trim.
You can also rename it, star it, open its folder or delete it. Deleted clips go
to the Recycle Bin, and **Undo** brings them back.

**Settings > Recording > Storage limit** works differently: above the limit, the
oldest clips are deleted for good. Clips with a star always stay. Set it to 0 to
keep everything.

## Sound

| Setting | What it records |
|---|---|
| Game | Only the game's own sound |
| Discord | Your friends in voice chat, on a separate track |
| Other apps | Everything the computer plays, such as music and your browser |
| Your voice | Your microphone, on a separate track |
| Noise cancellation | Quiets fans, hiss and keys in your voice |

When a clip has several tracks, the first one mixes them all, so it plays normally
anywhere. The separate tracks are there for editing.

The Discord setting covers the normal Discord app. For Discord in a browser, or
the PTB and Canary versions, turn on **Other apps**. Your friends' voices end up
in your clips, so let them know.

## "Clip that"

Turn it on in **Settings > Sound**. It listens only while a game is held, and
works even when **Your voice** is off.

It isn't perfect. In tests with computer voices it heard the phrase 34 times out
of 36, and 6 of 192 other sentences set it off. All 6 were "I saw the clip, that
was funny", which contains the same words. Background noise makes it miss more.

## Something isn't working

| Problem | Try this |
|---|---|
| It stays on "Waiting" | Add the game in **Settings > Games** |
| Your voice is missing | Turn on **Your voice** and check the microphone in **Settings > Sound** |
| Your friends are missing | Check that **Discord** is on and you use the normal Discord app |
| The picture freezes in clips | The processor may be full. Lower the frame rate or quality in **Settings > Recording** |
| Anything else | Run the checks in **Settings > Tests** |

## Privacy

- Attimo asks GitHub for the newest version when it starts and once a day. Nothing
  about you or your clips is sent. Turn it off in **Settings > App**.
- Clips are normal, unencrypted videos in the folder you choose.
- Settings, the clip list and a log are in `%LOCALAPPDATA%\attimo`.
- The microphone is used only for your voice, "clip that" and the microphone tests.
