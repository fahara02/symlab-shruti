/// The engine for this platform: `dart:ffi` natively, the WebAssembly module on the web.
library;

export 'core_native.dart' if (dart.library.js_interop) 'core_web.dart'
    show checkSettingsCore, loadCore, startCore;
