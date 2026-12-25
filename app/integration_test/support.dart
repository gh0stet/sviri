import 'dart:math';
import 'dart:typed_data';

import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter_test/flutter_test.dart';

/// Answers the file dialogs, which a test cannot click.
class FakeDialogs extends FileSelectorPlatform {
  FakeDialogs(this.answer);

  String answer;

  @override
  Future<String?> getDirectoryPathWithOptions(FileDialogOptions options) async => answer;

  @override
  Future<XFile?> openFile({
    List<XTypeGroup>? acceptedTypeGroups,
    String? initialDirectory,
    String? confirmButtonText,
  }) async => XFile(answer);

  @override
  Future<FileSaveLocation?> getSaveLocation({
    List<XTypeGroup>? acceptedTypeGroups,
    SaveDialogOptions options = const SaveDialogOptions(),
  }) async => FileSaveLocation(answer);
}

/// A tone of [seconds]. It has no title, so the app shows the file name.
Uint8List tone(int seconds, {String artist = '', String album = ''}) {
  const rate = 8000;
  final tags = BytesBuilder();
  void tag(String id, String value) {
    final text = [...value.codeUnits, 0];
    if (text.length.isOdd) text.add(0);
    tags.add([...id.codeUnits, text.length, 0, 0, 0, ...text]);
  }

  if (artist.isNotEmpty) tag('IART', artist);
  if (album.isNotEmpty) tag('IPRD', album);
  final info = [...'INFO'.codeUnits, ...tags.takeBytes()];
  final audio = rate * seconds * 2;
  final data = ByteData(44 + audio + 8 + info.length);
  void text(int at, String text) => data.buffer.asUint8List(at).setAll(0, text.codeUnits);
  void number(int at, int value) => data.setUint32(at, value, Endian.little);
  text(0, 'RIFF');
  number(4, data.lengthInBytes - 8);
  text(8, 'WAVEfmt ');
  number(16, 16);
  number(20, 1 | 1 << 16); // PCM, mono
  number(24, rate);
  number(28, rate * 2);
  number(32, 2 | 16 << 16); // 2 bytes per frame, 16 bits
  text(36, 'data');
  number(40, audio);
  text(44 + audio, 'LIST');
  number(48 + audio, info.length);
  data.buffer.asUint8List(52 + audio).setAll(0, info);
  for (var i = 0; i < rate * seconds; i++) {
    data.setInt16(44 + i * 2, (8000 * sin(i * 2 * pi * 440 / rate)).round(), Endian.little);
  }
  return data.buffer.asUint8List();
}

Future<void> waitFor(WidgetTester tester, String what, bool Function() condition) async {
  final waited = Stopwatch()..start();
  while (!condition()) {
    if (waited.elapsed > const Duration(seconds: 30)) fail('Waited too long for: $what');
    await tester.pump(const Duration(milliseconds: 50));
  }
}

bool shows(String text) => find.text(text).evaluate().isNotEmpty;
