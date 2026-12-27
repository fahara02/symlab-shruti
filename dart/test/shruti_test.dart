import 'dart:typed_data';

import 'package:symlab_shruti/symlab_shruti.dart';
import 'package:test/test.dart';

const settings = <String, Object?>{
  'language': 'en',
  'languages': [
    {
      'code': 'en',
      'scripts': ['latin']
    },
  ],
  'recognisers': [
    {'name': 'local'},
  ],
  'layout': {
    'fields': [
      {'id': 'notes'},
    ],
  },
  'liveWords': false,
};

List<Map<String, Object?>> wishes(Map<String, Object?> step) => [
      for (final wish in step['wishes']! as List<Object?>) wish! as Map<String, Object?>,
    ];

void main() {
  test('sound in parts is heard: the hear wish carries exactly the part', () {
    final dictation = ShrutiDictation.start(settings);
    final parts = ShrutiParts();
    var at = 0;
    Map<String, Object?>? last;
    for (var n = 0; n < 50; n++) {
      for (final frame in parts.frame(n * 320, Int16List.fromList(List.filled(320, 400)))) {
        last = dictation.sound(at++,
            part: frame.part, partStart: frame.partStart, offset: frame.offset, pcm: frame.pcm);
        expect((last['answer']! as Map)['kind'], 'taken');
      }
    }
    final step = dictation.step(at, parts.cut()!);
    final hear = wishes(step).firstWhere((wish) => wish['kind'] == 'hear');
    final sound = dictation.wishSound(hear['id']! as Map<String, Object?>);
    expect(sound, isNotNull);
    expect(sound!.length, 16000);
    expect(last, isNotNull);
    dictation.dispose();
  });

  test('a bad command is a ShrutiException naming where', () {
    final dictation = ShrutiDictation.start(settings);
    expect(
      () => dictation.step(1, {'kind': 'nonsense'}),
      throwsA(isA<ShrutiException>().having((e) => e.text, 'text', startsWith('command'))),
    );
    dictation.dispose();
  });

  test('refused settings name the problem', () {
    expect(() => ShrutiDictation.start({'language': 'xx'}), throwsA(isA<ShrutiException>()));
    expect(ShrutiDictation.checkSettings({'language': 'xx'}), isNotEmpty);
    expect(ShrutiDictation.checkSettings(settings), isEmpty);
    expect(() => ShrutiDictation.checkSettings({'language': 7}), throwsA(isA<ShrutiException>()));
  });

  test('a part is cut for length before the dictation limit', () {
    final parts = ShrutiParts(partSamplesMax: 16000);
    for (var n = 0; n < 50; n++) {
      parts.frame(n * 320, Int16List(320));
    }
    expect(parts.full, isTrue);
    expect(parts.cut(), {'kind': 'cut', 'part': 0, 'partStart': 0, 'length': 16000, 'voiced': true});
    expect(parts.openPart, isNull);
    parts.frame(16000, Int16List(320));
    expect(parts.openPart, 1);
  });

  test('the board and readiness answer as JSON', () {
    final dictation = ShrutiDictation.start(settings);
    expect(dictation.board(), isA<Map<String, Object?>>());
    expect(dictation.readiness(), isA<Map<String, Object?>>());
    dictation.dispose();
  });
}
