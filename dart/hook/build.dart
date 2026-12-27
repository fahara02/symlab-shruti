// Provides the Rust core (shruti-ffi) as a native code asset for the target being built:
//
// 1. SYMLAB_SHRUTI_LIB, when set: a library built elsewhere, used as it is;
// 2. in a checkout of the repository (the crates next to this package) with cargo on the
//    PATH: built from source for the target;
// 3. otherwise the prebuilt library of this version, from the GitHub release.
import 'dart:io';

import 'package:code_assets/code_assets.dart';
import 'package:hooks/hooks.dart';

const _crate = 'shruti-ffi';
const _library = 'shruti_ffi';
const _version = '1.0.0';
const _releases = 'https://github.com/fahara02/symlab-shruti/releases/download/shruti-ffi-v$_version';
const _override = 'SYMLAB_SHRUTI_LIB';

void main(List<String> args) async {
  await build(args, (input, output) async {
    if (!input.config.buildCodeAssets) return;
    final code = input.config.code;
    final file = code.targetOS.dylibFileName(_library);
    final target = _rustTarget(code);
    final destination = input.outputDirectory.resolve(file);
    final override = Platform.environment[_override];
    final workspace = input.packageRoot.resolve('../');
    if (override != null && override.isNotEmpty) {
      await File(override).copy(destination.toFilePath());
    } else if (File.fromUri(workspace.resolve('crates/$_crate/Cargo.toml')).existsSync() &&
        await _hasCargo()) {
      await _cargoBuild(workspace, target, file, destination);
      output.dependencies.add(workspace.resolve('crates/'));
    } else {
      await _download('$_releases/$target-$file', destination);
    }
    output.assets.code.add(CodeAsset(
      package: input.packageName,
      name: 'src/core_native.dart',
      linkMode: DynamicLoadingBundled(),
      file: destination,
    ));
  });
}

String _rustTarget(CodeConfig code) {
  final arch = code.targetArchitecture;
  final cpu = switch (arch) {
    Architecture.arm64 => 'aarch64',
    Architecture.x64 => 'x86_64',
    Architecture.arm => 'armv7',
    Architecture.ia32 => 'i686',
    _ => throw UnsupportedError('Shruti has no build for $arch'),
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
    final os => throw UnsupportedError('Shruti has no build for $os'),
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
  final built = workspace.resolve('target/$target/release/$file');
  await File.fromUri(built).copy(destination.toFilePath());
}

Future<void> _download(String url, Uri destination) async {
  final client = HttpClient();
  try {
    final request = await client.getUrl(Uri.parse(url));
    final response = await request.close();
    if (response.statusCode != 200) {
      throw Exception('no prebuilt Shruti core at $url (${response.statusCode}); set $_override '
          'to a library you built with `cargo build --release -p $_crate`');
    }
    await response.pipe(File.fromUri(destination).openWrite());
  } finally {
    client.close();
  }
}
