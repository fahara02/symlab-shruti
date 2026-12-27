/// The Rust engine's functions as the Dart side calls them: `dart:ffi` natively, the
/// WebAssembly module on the web. Text crosses as UTF-8; each answer is (ok, text).
library;

import 'dart:typed_data';

/// One dictation in the Rust engine.
abstract interface class ShrutiCore {
  /// A command as JSON.
  (bool, String) step(double atMs, String command);

  /// A frame of sound.
  (bool, String) sound(double atMs, int part, int partStart, int offset, Int16List pcm);

  /// The sound of an awaited wish, or null.
  Int16List? wishSound(int epoch, int number);

  /// The board.
  (bool, String) board();

  /// The board's changes since a sequence number.
  (bool, String) boardChanges(int since);

  /// The events after a sequence number.
  (bool, String) events(int after);

  /// Readiness to sign off.
  (bool, String) readiness();

  /// The history.
  (bool, String) history();

  /// Problems an addField would meet.
  (bool, String) checkField(String field);

  /// The rule placer's answer to a place wish.
  (bool, String) placeByRules(String wish, String description);

  /// Frees the dictation.
  void free();
}
