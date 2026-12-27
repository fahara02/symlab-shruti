import 'dart:convert';
import 'dart:typed_data';

import 'core.dart';
import 'open_core.dart';

/// JSON the engine refused, or settings with problems: where, and what.
final class ShrutiException implements Exception {
  /// A problem; [text] is `path: problem`.
  const ShrutiException(this.text);

  /// The engine's sentence.
  final String text;

  @override
  String toString() => 'ShrutiException($text)';
}

Object? _decode((bool, String) answer) {
  final (ok, text) = answer;
  if (!ok) throw ShrutiException(text);
  return jsonDecode(text);
}

Map<String, Object?> _object((bool, String) answer) => _decode(answer)! as Map<String, Object?>;

/// A dictation into a form. Commands and steps are JSON values with the shapes of the
/// JavaScript packages (camelCase keys, a `kind` tag); sound goes in as samples.
final class ShrutiDictation {
  ShrutiDictation._(this._core, this.firstStep);

  /// Starts a dictation from [settings] at [atMs]. Throws [ShrutiException] with every
  /// problem when the settings are refused.
  factory ShrutiDictation.start(Map<String, Object?> settings, {int atMs = 0}) {
    final (core, first) = startCore(jsonEncode(settings), atMs.toDouble());
    final step = _object(first);
    if (core == null) throw ShrutiException(first.$2);
    return ShrutiDictation._(core, step);
  }

  /// Loads the engine on the web, from [bytes] you hold or from [wasm] (your own URL; by default
  /// the package's asset); nothing is fetched from anywhere else. Does nothing elsewhere.
  static Future<void> load({Uri? wasm, Uint8List? bytes}) => loadCore(wasm: wasm, bytes: bytes);

  /// The problems of [settings], each with its path and message; empty when they are valid.
  /// Throws [ShrutiException] only for JSON of the wrong shape.
  static List<Object?> checkSettings(Map<String, Object?> settings) =>
      _decode(checkSettingsCore(jsonEncode(settings)))! as List<Object?>;

  final ShrutiCore _core;
  bool _freed = false;

  /// The first step: its events and wishes.
  final Map<String, Object?> firstStep;

  /// Takes one command; returns its step.
  Map<String, Object?> step(int atMs, Map<String, Object?> command) =>
      _object(_core.step(atMs.toDouble(), jsonEncode(command)));

  /// Takes a frame of sound of [part], which starts at [partStart] on the dictation's clock;
  /// [offset] is the frame's first sample within the part. Returns its step.
  Map<String, Object?> sound(int atMs,
          {required int part, required int partStart, required int offset, required Int16List pcm}) =>
      _object(_core.sound(atMs.toDouble(), part, partStart, offset, pcm));

  /// The sound of an awaited `hear` or `readLive` wish ([id] as the wish gives it:
  /// `{epoch, number}`), to send to a recogniser; null once it is answered or forgotten.
  Int16List? wishSound(Map<String, Object?> id) => _core.wishSound(id['epoch']! as int, id['number']! as int);

  /// The form as it stands.
  Map<String, Object?> board() => _object(_core.board());

  /// What changed on the board since event [since].
  Map<String, Object?> boardChanges(int since) => _object(_core.boardChanges(since));

  /// The events after [after].
  Object? events(int after) => _decode(_core.events(after));

  /// Whether the dictation may be signed off, and what stands in the way.
  Map<String, Object?> readiness() => _object(_core.readiness());

  /// The dictation's history.
  Object? history() => _decode(_core.history());

  /// The problems an `addField` command would meet with [field]; empty when it would be added.
  List<Object?> checkField(Map<String, Object?> field) =>
      _decode(_core.checkField(jsonEncode(field)))! as List<Object?>;

  /// The rule placer's answer to a `place` wish, for a description of the form.
  Map<String, Object?> placeByRules(Map<String, Object?> wish, Map<String, Object?> description) =>
      _object(_core.placeByRules(jsonEncode(wish), jsonEncode(description)));

  /// Frees the dictation.
  void dispose() {
    if (_freed) return;
    _freed = true;
    _core.free();
  }
}

/// Numbers a stream of 16 kHz sound into a dictation's parts, cut where the host says (its own
/// speech detector, a button, the boundaries it already uses) and never longer than
/// [partSamplesMax]. Feed it every frame with [frame]; it gives the dictation's commands.
final class ShrutiParts {
  /// Parts from [firstPart], cut at [partSamplesMax] at the latest (28 s by default, below
  /// the dictation's 30 s).
  ShrutiParts({this.partSamplesMax = 28 * 16000, int firstPart = 0}) : _next = firstPart;

  /// The longest part, in samples.
  final int partSamplesMax;
  int _next;
  int? _part;
  int _start = 0;
  int _length = 0;

  /// The part sound is going to, or null between parts.
  int? get openPart => _part;

  /// One frame at 16 kHz offset [sampleOffset]: a `sound` command for the open part (opening one
  /// when none is open), and a cut when the part reached its longest.
  List<ShrutiSound> frame(int sampleOffset, Int16List pcm) {
    final part = _part ?? _open(sampleOffset);
    final out = [ShrutiSound(part, _start, sampleOffset - _start, pcm)];
    _length = sampleOffset - _start + pcm.length;
    return out;
  }

  /// Whether the open part is due to be cut for length.
  bool get full => _part != null && _length >= partSamplesMax;

  /// The host cuts here: the `cut` command for the open part, or null when none is open.
  /// [voiced]: the host heard a voice in it (say true when unknown).
  Map<String, Object?>? cut({bool voiced = true}) {
    final part = _part;
    if (part == null) return null;
    _part = null;
    return {'kind': 'cut', 'part': part, 'partStart': _start, 'length': _length, 'voiced': voiced};
  }

  /// The host drops the open part: the `discard` command, or null.
  Map<String, Object?>? discard() {
    final part = _part;
    if (part == null) return null;
    _part = null;
    return {'kind': 'discard', 'part': part};
  }

  int _open(int sampleOffset) {
    _part = _next++;
    _start = sampleOffset;
    _length = 0;
    return _part!;
  }
}

/// A frame of sound for [ShrutiDictation.sound].
final class ShrutiSound {
  /// A frame.
  const ShrutiSound(this.part, this.partStart, this.offset, this.pcm);

  /// The part.
  final int part;

  /// Its first sample on the dictation's clock.
  final int partStart;

  /// The frame's first sample within the part.
  final int offset;

  /// The samples.
  final Int16List pcm;
}
