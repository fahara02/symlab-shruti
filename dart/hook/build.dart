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
  // Filled from the release's files when this version is published.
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
