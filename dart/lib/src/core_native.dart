/// The Rust engine through `dart:ffi`; the library comes with the package's build hook.
@DefaultAsset('package:symlab_shruti/src/core_native.dart')
library;

import 'dart:convert';
import 'dart:ffi';
import 'dart:typed_data';

import 'core.dart';

final class _Text extends Opaque {}

final class _Dictation extends Opaque {}

@Native<Pointer<_Text> Function(Pointer<Uint8>, Size)>(symbol: 'shruti_check_settings')
external Pointer<_Text> _checkSettings(Pointer<Uint8> settings, int length);
@Native<Pointer<_Dictation> Function(Pointer<Uint8>, Size, Double, Pointer<Pointer<_Text>>)>(
    symbol: 'shruti_start')
external Pointer<_Dictation> _start(
    Pointer<Uint8> settings, int length, double atMs, Pointer<Pointer<_Text>> first);
@Native<Void Function(Pointer<_Dictation>)>(symbol: 'shruti_free')
external void _free(Pointer<_Dictation> dictation);
@Native<Pointer<_Text> Function(Pointer<_Dictation>, Double, Pointer<Uint8>, Size)>(symbol: 'shruti_step')
external Pointer<_Text> _step(Pointer<_Dictation> dictation, double atMs, Pointer<Uint8> command, int length);
@Native<Pointer<_Text> Function(Pointer<_Dictation>, Double, Uint32, Double, Double, Pointer<Int16>, Size)>(
    symbol: 'shruti_sound')
external Pointer<_Text> _sound(Pointer<_Dictation> dictation, double atMs, int part, double partStart,
    double offset, Pointer<Int16> pcm, int length);
@Native<Double Function(Pointer<_Dictation>, Uint32, Double, Pointer<Int16>, Size)>(
    symbol: 'shruti_wish_sound')
external double _wishSound(
    Pointer<_Dictation> dictation, int epoch, double number, Pointer<Int16> out, int capacity);
@Native<Pointer<_Text> Function(Pointer<_Dictation>)>(symbol: 'shruti_board')
external Pointer<_Text> _board(Pointer<_Dictation> dictation);
@Native<Pointer<_Text> Function(Pointer<_Dictation>, Double)>(symbol: 'shruti_board_changes')
external Pointer<_Text> _boardChanges(Pointer<_Dictation> dictation, double since);
@Native<Pointer<_Text> Function(Pointer<_Dictation>, Double)>(symbol: 'shruti_events')
external Pointer<_Text> _events(Pointer<_Dictation> dictation, double after);
@Native<Pointer<_Text> Function(Pointer<_Dictation>)>(symbol: 'shruti_readiness')
external Pointer<_Text> _readiness(Pointer<_Dictation> dictation);
@Native<Pointer<_Text> Function(Pointer<_Dictation>)>(symbol: 'shruti_history')
external Pointer<_Text> _history(Pointer<_Dictation> dictation);
@Native<Pointer<_Text> Function(Pointer<_Dictation>, Pointer<Uint8>, Size)>(symbol: 'shruti_check_field')
external Pointer<_Text> _checkField(Pointer<_Dictation> dictation, Pointer<Uint8> field, int length);
@Native<Pointer<_Text> Function(Pointer<_Dictation>, Pointer<Uint8>, Size, Pointer<Uint8>, Size)>(
    symbol: 'shruti_place_by_rules')
external Pointer<_Text> _placeByRules(Pointer<_Dictation> dictation, Pointer<Uint8> wish, int wishLength,
    Pointer<Uint8> description, int descriptionLength);
@Native<Uint32 Function(Pointer<_Text>)>(symbol: 'shruti_text_ok', isLeaf: true)
external int _textOk(Pointer<_Text> text);
@Native<Pointer<Uint8> Function(Pointer<_Text>)>(symbol: 'shruti_text_ptr', isLeaf: true)
external Pointer<Uint8> _textPtr(Pointer<_Text> text);
@Native<Size Function(Pointer<_Text>)>(symbol: 'shruti_text_len', isLeaf: true)
external int _textLen(Pointer<_Text> text);
@Native<Void Function(Pointer<_Text>)>(symbol: 'shruti_text_free', isLeaf: true)
external void _textFree(Pointer<_Text> text);
@Native<Pointer<Uint8> Function(Size)>(symbol: 'shruti_alloc', isLeaf: true)
external Pointer<Uint8> _alloc(int length);
@Native<Void Function(Pointer<Uint8>, Size)>(symbol: 'shruti_dealloc', isLeaf: true)
external void _dealloc(Pointer<Uint8> pointer, int length);

/// Nothing to load natively: the library is bundled by the build hook.
Future<void> loadCore({Uri? wasm, Uint8List? bytes}) async {}

(bool, String) _take(Pointer<_Text> text) {
  final ok = _textOk(text) == 1;
  final value = utf8.decode(_textPtr(text).asTypedList(_textLen(text)));
  _textFree(text);
  return (ok, value);
}

/// Runs [body] with [text] as UTF-8 bytes in the library's memory.
T _withText<T>(String text, T Function(Pointer<Uint8> bytes, int length) body) {
  final encoded = utf8.encode(text);
  final size = encoded.isEmpty ? 1 : encoded.length;
  final bytes = _alloc(size);
  try {
    bytes.asTypedList(encoded.length).setAll(0, encoded);
    return body(bytes, encoded.length);
  } finally {
    _dealloc(bytes, size);
  }
}

/// Checks settings: (ok, checked settings or problems).
(bool, String) checkSettingsCore(String settings) =>
    _withText(settings, (bytes, length) => _take(_checkSettings(bytes, length)));

/// Starts a dictation: the core (null when refused) and the first step or the problem.
(ShrutiCore?, (bool, String)) startCore(String settings, double atMs) => _withText(settings, (bytes, length) {
      final first = _alloc(8).cast<Pointer<_Text>>();
      try {
        final dictation = _start(bytes, length, atMs, first);
        final answer = _take(first.value);
        return (dictation == nullptr ? null : _NativeCore(dictation), answer);
      } finally {
        _dealloc(first.cast(), 8);
      }
    });

final class _NativeCore implements ShrutiCore {
  _NativeCore(this._dictation);

  Pointer<_Dictation> _dictation;

  @override
  (bool, String) step(double atMs, String command) =>
      _withText(command, (bytes, length) => _take(_step(_dictation, atMs, bytes, length)));

  @override
  (bool, String) sound(double atMs, int part, int partStart, int offset, Int16List pcm) {
    final size = pcm.isEmpty ? 2 : pcm.length * 2;
    final samples = _alloc(size).cast<Int16>();
    try {
      samples.asTypedList(pcm.length).setAll(0, pcm);
      return _take(
          _sound(_dictation, atMs, part, partStart.toDouble(), offset.toDouble(), samples, pcm.length));
    } finally {
      _dealloc(samples.cast(), size);
    }
  }

  @override
  Int16List? wishSound(int epoch, int number) {
    final length = _wishSound(_dictation, epoch, number.toDouble(), nullptr, 0);
    if (length < 0) return null;
    final count = length.toInt();
    final size = count == 0 ? 2 : count * 2;
    final out = _alloc(size).cast<Int16>();
    try {
      _wishSound(_dictation, epoch, number.toDouble(), out, count);
      return Int16List.fromList(out.asTypedList(count));
    } finally {
      _dealloc(out.cast(), size);
    }
  }

  @override
  (bool, String) board() => _take(_board(_dictation));

  @override
  (bool, String) boardChanges(int since) => _take(_boardChanges(_dictation, since.toDouble()));

  @override
  (bool, String) events(int after) => _take(_events(_dictation, after.toDouble()));

  @override
  (bool, String) readiness() => _take(_readiness(_dictation));

  @override
  (bool, String) history() => _take(_history(_dictation));

  @override
  (bool, String) checkField(String field) =>
      _withText(field, (bytes, length) => _take(_checkField(_dictation, bytes, length)));

  @override
  (bool, String) placeByRules(String wish, String description) => _withText(
      wish,
      (w, wLength) =>
          _withText(description, (d, dLength) => _take(_placeByRules(_dictation, w, wLength, d, dLength))));

  @override
  void free() {
    if (_dictation == nullptr) return;
    _free(_dictation);
    _dictation = nullptr;
  }
}
