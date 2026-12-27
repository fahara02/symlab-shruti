// Provides the Rust core (shruti-ffi) as a native code asset for the target being built. The app
// chooses in its pubspec.yaml (paths relative to it):
//
//   hooks:
//     user_defines:
//       symlab_shruti:
//         lib: path/to/a/library/you/built        # 1. used as it is
//         lib_dir: path/to/the/release/files      # 2. offline: <rust target>-<file>
//         build_from_source: true                 # 3. cargo, in a checkout of the repository
//
// With none of them, 4: the prebuilt library of this version from the GitHub release. Cargo
// never runs unless build_from_source is true. A prebuilt library (2 and 4) must match its
// SHA-256 below, or the build fails.
import 'dart:io';

import 'package:code_assets/code_assets.dart';
import 'package:crypto/crypto.dart';
import 'package:hooks/hooks.dart';

const _crate = 'shruti-ffi';
const _library = 'shruti_ffi';
const _version = '1.0.0';
const _releases = 'https://github.com/fahara02/symlab-shruti/releases/download/shruti-ffi-v$_version';

/// The SHA-256 of each release file of this version.
const _sha256 = <String, String>{
  // From the release shruti-ffi-v1.0.0 (its SHA256SUMS).
  'aarch64-apple-ios-libshruti_ffi.dylib': '3e682d0529c0abf1e7b2b9864ac4620f57a988e8f0a37f2fefcd6a18283bb3be',
  'aarch64-apple-ios-sim-libshruti_ffi.dylib':
      '558c2daa95c6e0f144d93ca79c9d05abb91425be7889053744d9087dd76b6dd6',
  'aarch64-linux-android-libshruti_ffi.so':
      '6720b48d3325a4a87d9a283a5d73f7d1f7af55ae300c87e2bc2f4a2b49b2548f',
  'aarch64-pc-windows-msvc-shruti_ffi.dll':
      'cd754bae759cbaeb62fb44a2dab4d5e79084be832fbf4531d28672b1eff8e3bb',
  'aarch64-unknown-linux-gnu-libshruti_ffi.so':
      '7643871746be0ca4749451e620312971835f4796ce8f5f5b9c5c81af0940daf2',
  'armv7-linux-androideabi-libshruti_ffi.so':
      'cc5e1e40dbc0961c490a3904c2207b3eaa56e824d589475c8c8df77a3c1d6163',
  'i686-linux-android-libshruti_ffi.so': 'a6fdba07a98f6582cc0bf27829081c01f531df371dfe0dc255f1e4e5817407d4',
  'wasm32-unknown-unknown-shruti_ffi.wasm':
      '6a94eb9d3fa8168edc13f23d36bd157b798bc96185665fb4c29d08389e288d2b',
  'x86_64-apple-darwin-libshruti_ffi.dylib':
      '754eb330e815f4fa8b9e07ff7a264d74d7fd5fccf0694d4563d52eb08adf5e6b',
  'x86_64-apple-ios-libshruti_ffi.dylib': '6029f33b0b83bde94a6fe116a80b51401ddc326904165369ab3cd6274cd65610',
  'x86_64-linux-android-libshruti_ffi.so': '6af49a1687d1399236ee031847207eed149e970e6195214daef43380d7850db0',
  'x86_64-pc-windows-msvc-shruti_ffi.dll': '9b00751b774287f60c0ca0a09e6e348476600bfee8129805ff39ce7902273e70',
  'x86_64-unknown-linux-gnu-libshruti_ffi.so':
      '8c19988b7deb232fbdec4d78dd380d23a8c11ccb06a0289b69502e26c247c299',
};

void main(List<String> args) async {
  await build(args, (input, output) async {
    if (!input.config.buildCodeAssets) return;
    final code = input.config.code;
    final file = code.targetOS.dylibFileName(_library);
    final target = _rustTarget(code);
    final released = '$target-$file';
    final destination = input.outputDirectory.resolve(file);
    final library = input.userDefines.path('lib');
    final folder = input.userDefines.path('lib_dir');
    final fromSource = input.userDefines['build_from_source'] == true;
    final workspace = input.packageRoot.resolve('../');
    if (library != null) {
      output.dependencies.add(library);
      await File.fromUri(library).copy(destination.toFilePath());
    } else if (folder != null) {
      output.dependencies.add(folder);
      await _checked(await File.fromUri(folder.resolve(released)).readAsBytes(), released, destination);
    } else if (fromSource) {
      if (!File.fromUri(workspace.resolve('crates/$_crate/Cargo.toml')).existsSync() || !await _hasCargo()) {
        throw Exception('build_from_source needs a checkout of the repository and cargo on the PATH');
      }
      await _cargoBuild(workspace, target, file, destination);
      output.dependencies.add(workspace.resolve('crates/'));
    } else {
      await _checked(await _download('$_releases/$released'), released, destination);
    }
    output.assets.code.add(CodeAsset(
      package: input.packageName,
      name: 'src/core_native.dart',
      linkMode: DynamicLoadingBundled(),
      file: destination,
    ));
  });
}

/// Writes [bytes] to [destination] only if they are the release file's pinned bytes.
Future<void> _checked(List<int> bytes, String released, Uri destination) async {
  final pinned = _sha256[released];
  if (pinned == null) {
    throw Exception('no pinned SHA-256 for $released in $_crate $_version: build from source, '
        'or set the user-define lib to a library you built');
  }
  final actual = sha256.convert(bytes).toString();
  if (actual != pinned) {
    throw Exception('$released does not match its pinned SHA-256 ($actual, not $pinned): refused');
  }
  await File.fromUri(destination).writeAsBytes(bytes);
}

String _rustTarget(CodeConfig code) {
  final arch = code.targetArchitecture;
  final cpu = switch (arch) {
    Architecture.arm64 => 'aarch64',
    Architecture.x64 => 'x86_64',
    Architecture.arm => 'armv7',
    Architecture.ia32 => 'i686',
    _ => throw UnsupportedError('$_crate has no build for $arch'),
  };
  return switch (code.targetOS) {
    OS.linux => '$cpu-unknown-linux-gnu',
    OS.windows => '$cpu-pc-windows-msvc',
    OS.macOS => '$cpu-apple-darwin',
    OS.iOS when code.iOS.targetSdk == IOSSdk.iPhoneSimulator =>
      arch == Architecture.x64 ? 'x86_64-apple-ios' : 'aarch64-apple-ios-sim',
    OS.iOS => 'aarch64-apple-ios',
    OS.android when arch == Architecture.arm => 'armv7-linux-androideabi',
    OS.android => '$cpu-linux-android',
    final os => throw UnsupportedError('$_crate has no build for $os'),
  };
}

Future<bool> _hasCargo() async {
  try {
    return (await Process.run('cargo', ['--version'])).exitCode == 0;
  } on ProcessException {
    return false;
  }
}

Future<void> _cargoBuild(Uri workspace, String target, String file, Uri destination) async {
  final result = await Process.run(
    'cargo',
    ['build', '--release', '--package', _crate, '--target', target],
    workingDirectory: workspace.toFilePath(),
  );
  if (result.exitCode != 0) {
    throw Exception('cargo build of $_crate for $target failed:\n${result.stderr}');
  }
  await File.fromUri(workspace.resolve('target/$target/release/$file')).copy(destination.toFilePath());
}

Future<List<int>> _download(String url) async {
  final client = HttpClient();
  try {
    final response = await (await client.getUrl(Uri.parse(url))).close();
    if (response.statusCode != 200) {
      throw Exception(
          'no prebuilt library at $url (${response.statusCode}); set the user-define lib or lib_dir');
    }
    final bytes = <int>[];
    await response.forEach(bytes.addAll);
    return bytes;
  } finally {
    client.close();
  }
}
