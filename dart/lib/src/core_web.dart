/// The Rust engine as a WebAssembly module, through `dart:js_interop`. Call [loadCore] once
/// before the first dictation (it fetches `shruti_ffi.wasm`).
library;

import 'dart:convert';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:typed_data';

import 'core.dart';

@JS('fetch')
external JSPromise<JSObject> _fetch(JSString url);

@JS('WebAssembly.instantiate')
external JSPromise<JSObject> _instantiate(JSArrayBuffer bytes, JSObject imports);

extension type _Response(JSObject _) implements JSObject {
  external JSPromise<JSArrayBuffer> arrayBuffer();
  external bool get ok;
  external int get status;
}

JSObject? _exports;

/// Loads the module from [bytes] you hold, or fetches it from [wasm] (default: the package's
/// asset path in a Flutter web build). Nothing is downloaded from anywhere else. Needs only
/// `'wasm-unsafe-eval'` in a content security policy (and the URL allowed by `connect-src`).
Future<void> loadCore({Uri? wasm, Uint8List? bytes}) async {
  if (_exports != null) return;
  JSArrayBuffer buffer;
  if (bytes != null) {
    buffer = bytes.buffer.toJS;
  } else {
    final url = (wasm ?? Uri.parse('assets/packages/symlab_shruti/web/shruti_ffi.wasm')).toString();
    final response = _Response(await _fetch(url.toJS).toDart);
    if (!response.ok) throw StateError('could not fetch $url (${response.status})');
    buffer = await response.arrayBuffer().toDart;
  }
  final result = await _instantiate(buffer, JSObject()).toDart;
  _exports = (result['instance'] as JSObject)['exports'] as JSObject;
}

JSObject get _x {
  final exports = _exports;
  if (exports == null) {
    throw StateError('call `await ShrutiDictation.load()` before the first dictation on the web');
  }
  return exports;
}

double _call(String name, List<JSAny?> arguments) =>
    _x.callMethodVarArgs<JSNumber>(name.toJS, arguments).toDartDouble;

Uint8List get _bytes => ((_x['memory'] as JSObject)['buffer'] as JSArrayBuffer).toDart.asUint8List();

void _void(String name, List<JSAny?> arguments) => _x.callMethodVarArgs<JSAny?>(name.toJS, arguments);

ByteData get _memory => ((_x['memory'] as JSObject)['buffer'] as JSArrayBuffer).toDart.asByteData();

int _alloc(int bytes) => _call('shruti_alloc', [bytes.toJS]).toInt();

void _dealloc(int pointer, int bytes) => _void('shruti_dealloc', [pointer.toJS, bytes.toJS]);

(bool, String) _take(int text) {
  final ok = _call('shruti_text_ok', [text.toJS]) == 1;
  final pointer = _call('shruti_text_ptr', [text.toJS]).toInt();
  final length = _call('shruti_text_len', [text.toJS]).toInt();
  final value = utf8.decode(_bytes.sublist(pointer, pointer + length));
  _void('shruti_text_free', [text.toJS]);
  return (ok, value);
}

T _withText<T>(String text, T Function(int bytes, int length) body) {
  final encoded = utf8.encode(text);
  final size = encoded.isEmpty ? 1 : encoded.length;
  final bytes = _alloc(size);
  try {
    _bytes.setAll(bytes, encoded);
    return body(bytes, encoded.length);
  } finally {
    _dealloc(bytes, size);
  }
}

/// Checks settings: (ok, checked settings or problems).
(bool, String) checkSettingsCore(String settings) => _withText(
    settings, (bytes, length) => _take(_call('shruti_check_settings', [bytes.toJS, length.toJS]).toInt()));

/// Starts a dictation: the core (null when refused) and the first step or the problem.
(ShrutiCore?, (bool, String)) startCore(String settings, double atMs) => _withText(settings, (bytes, length) {
      final first = _alloc(8);
      try {
        final dictation = _call('shruti_start', [bytes.toJS, length.toJS, atMs.toJS, first.toJS]).toInt();
        final answer = _take(_memory.getUint32(first, Endian.little));
        return (dictation == 0 ? null : _WebCore(dictation), answer);
      } finally {
        _dealloc(first, 8);
      }
    });

final class _WebCore implements ShrutiCore {
  _WebCore(this._dictation);

  int _dictation;

  JSNumber get _d => _dictation.toJS;

  (bool, String) _text(String name, [List<JSAny?> rest = const []]) =>
      _take(_call(name, [_d, ...rest]).toInt());

  @override
  (bool, String) step(double atMs, String command) =>
      _withText(command, (bytes, length) => _text('shruti_step', [atMs.toJS, bytes.toJS, length.toJS]));

  @override
  (bool, String) sound(double atMs, int part, int partStart, int offset, Int16List pcm) {
    final size = pcm.isEmpty ? 2 : pcm.length * 2;
    final samples = _alloc(size);
    try {
      final memory = _memory;
      for (var i = 0; i < pcm.length; i++) {
        memory.setInt16(samples + i * 2, pcm[i], Endian.little);
      }
      return _text('shruti_sound', [
        atMs.toJS,
        part.toJS,
        partStart.toDouble().toJS,
        offset.toDouble().toJS,
        samples.toJS,
        pcm.length.toJS,
      ]);
    } finally {
      _dealloc(samples, size);
    }
  }

  @override
  Int16List? wishSound(int epoch, int number) {
    final length = _call('shruti_wish_sound', [_d, epoch.toJS, number.toDouble().toJS, 0.toJS, 0.toJS]);
    if (length < 0) return null;
    final count = length.toInt();
    final size = count == 0 ? 2 : count * 2;
    final out = _alloc(size);
    try {
      _call('shruti_wish_sound', [_d, epoch.toJS, number.toDouble().toJS, out.toJS, count.toJS]);
      final memory = _memory;
      return Int16List.fromList(
          [for (var i = 0; i < count; i++) memory.getInt16(out + i * 2, Endian.little)]);
    } finally {
      _dealloc(out, size);
    }
  }

  @override
  (bool, String) board() => _text('shruti_board');

  @override
  (bool, String) boardChanges(int since) => _text('shruti_board_changes', [since.toDouble().toJS]);

  @override
  (bool, String) events(int after) => _text('shruti_events', [after.toDouble().toJS]);

  @override
  (bool, String) readiness() => _text('shruti_readiness');

  @override
  (bool, String) history() => _text('shruti_history');

  @override
  (bool, String) checkField(String field) =>
      _withText(field, (bytes, length) => _text('shruti_check_field', [bytes.toJS, length.toJS]));

  @override
  (bool, String) placeByRules(String wish, String description) => _withText(
      wish,
      (w, wLength) => _withText(description,
          (d, dLength) => _text('shruti_place_by_rules', [w.toJS, wLength.toJS, d.toJS, dLength.toJS])));

  @override
  void free() {
    if (_dictation == 0) return;
    _void('shruti_free', [_d]);
    _dictation = 0;
  }
}
