# symlab_shruti

Dictation into a form, deterministic: sound in parts and commands in, numbered events and the
form's board out. The engine is Shruti's Rust core, through `dart:ffi` on Android, iOS, macOS,
Windows and Linux and as WebAssembly on the web, giving the same JSON as the npm packages,
byte for byte.

```dart
import 'package:symlab_shruti/symlab_shruti.dart';

final dictation = ShrutiDictation.start(settings); // a JSON map, as in docs/javascript.md
final parts = ShrutiParts(); // numbers your sound into parts

void onFrame(int sampleOffset, Int16List pcm) {
  for (final frame in parts.frame(sampleOffset, pcm)) {
    handle(dictation.sound(now(), part: frame.part, partStart: frame.partStart, offset: frame.offset, pcm: frame.pcm));
  }
}

void onPhraseEnd() => handle(dictation.step(now(), parts.cut()!)); // your boundary

void handle(Map<String, Object?> step) {
  for (final wish in step['wishes'] as List) {
    if (wish['kind'] == 'hear') {
      final sound = dictation.wishSound(wish['id']); // send it to a recogniser, then:
      // dictation.step(now(), {'kind': 'result', 'wish': wish['id'], 'answer': {...}});
    }
  }
}
```

Parts are cut where you say: your speech detector, a button, or the boundaries you already
use. `ShrutiParts` only numbers them and cuts one that reaches its longest (28 s).

On the web, `await ShrutiDictation.load()` once first. `SYMLAB_SHRUTI_LIB` points the build
hook at a library you built yourself.
