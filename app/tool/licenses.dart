import 'dart:convert';
import 'dart:io';

/// Collects the licenses of the Rust code in the apps for the license page, where the ones of the
/// Dart packages are by themselves. Run in `app/` after Cargo.lock has changed:
///
///     dart tool/licenses.dart
///
/// Only a mention of the license is left where the author has not put its text into the crate.
Future<void> main() async {
  final names = <String, Set<String>>{};
  for (final target in ['x86_64-pc-windows-msvc', 'aarch64-linux-android']) {
    for (final crate in await _crates(target)) {
      names.putIfAbsent(_license(crate), () => {}).add(crate['name']! as String);
    }
  }
  final blocks = [
    for (final MapEntry(key: text, value: crates) in names.entries)
      '${(crates.toList()..sort()).join('\n')}\n\n$text\n',
  ]..sort();
  // The format of Flutter, which packs the file with its own.
  File('licenses/rust.txt').writeAsStringSync(blocks.join('\n${'-' * 80}\n'));
}

/// Everything from others that ends up in the bridge for [target].
Future<Iterable<Map<String, Object?>>> _crates(String target) async {
  final result = await Process.run('cargo', [
    'metadata',
    '--format-version=1',
    '--locked',
    '--filter-platform=$target',
  ], stdoutEncoding: utf8);
  if (result.exitCode != 0) throw Exception(result.stderr);
  final metadata = jsonDecode(result.stdout as String) as Map<String, Object?>;
  List<Map<String, Object?>> list(Object? json) => (json! as List).cast();
  final packages = {for (final package in list(metadata['packages'])) package['id']: package};
  final nodes = {for (final node in list((metadata['resolve']! as Map)['nodes'])) node['id']: node};
  final open = [packages.values.firstWhere((p) => p['name'] == 'music_bridge')['id']];
  final found = <Object?>{};
  while (open.isNotEmpty) {
    final id = open.removeLast();
    if (!found.add(id)) continue;
    for (final dependency in list(nodes[id]!['deps'])) {
      // Not what is only for tests and for building.
      final ships = list(dependency['dep_kinds']).any((kind) => kind['kind'] == null);
      if (ships) open.add(dependency['pkg']);
    }
  }
  return found.map((id) => packages[id]!).where((package) => package['source'] != null);
}

final _fileName = RegExp('^(licen[sc]e|copying|copyright|notice|unlicense)', caseSensitive: false);

String _license(Map<String, Object?> crate) {
  final files =
      File(crate['manifest_path']! as String).parent
          .listSync()
          .whereType<File>()
          .where((file) => _fileName.hasMatch(file.uri.pathSegments.last))
          .toList()
        ..sort((a, b) => a.path.compareTo(b.path));
  final expression = crate['license'] as String?;
  // Where the user may choose, the shortest that is common.
  if (expression != null && !expression.contains('AND') && expression.contains('MIT')) {
    final mit = files.where((file) => file.path.toUpperCase().endsWith('MIT')).firstOrNull;
    if (mit != null) return _clean(mit.readAsStringSync());
  }
  if (files.isNotEmpty) return files.map((file) => _clean(file.readAsStringSync())).join('\n\n');
  final authors = (crate['authors']! as List).join(', ');
  return [
    'License: ${expression ?? 'see the source'}',
    if (authors.isNotEmpty) 'Copyright $authors',
    'Source: ${crate['repository'] ?? 'https://crates.io/crates/${crate['name']}'}',
  ].join('\n');
}

/// Without differences in the line breaks, which would show the same text twice. The line that
/// ends a block must not be in it.
String _clean(String text) =>
    text.replaceAll('\r\n', '\n').trim().replaceAll(RegExp(r'^-{80}$', multiLine: true), '-' * 79);
