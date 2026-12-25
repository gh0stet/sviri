import 'dart:async';
import 'dart:io';
import 'dart:typed_data' show BytesBuilder;
import 'dart:ui' show AppExitType;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../library_model.dart';
import '../rust/api/update.dart';
import '../settings.dart';
import '../version.dart';

const _automatic = Setting('checkForUpdates', false);

enum UpdateStep { idle, checking, upToDate, available, downloading, installing }

/// Looks for a new version, and replaces the app with it. It goes online when the user asks for it,
/// or once a day if they turned that on, and sends nothing but the request for the file.
///
/// The server is not trusted. Rust checks that what it says is signed by us, and that the installer
/// is the one that was signed. The rest is up to `installer/music.iss`.
class Updater extends ChangeNotifier {
  Updater(
    this._settings, {
    required String dataDir,
    this.notice = _notice,
    this.version = appVersion,
    this.keys = const [],
    this.quit = _quit,
  }) : _dir = Directory('$dataDir/update') {
    unawaited(_deleteDownloads());
    _checkDaily();
  }

  /// Leads to the newest release. Installed copies ask here for as long as they exist, so the
  /// address has to keep working. It holds one notice for each system the app has an installer for.
  static const _notice =
      'https://github.com/gh0stet/music-app-downloads/releases/latest/download/windows-x64.json';

  static bool get supported => Platform.isWindows;

  final Settings _settings;
  final Directory _dir;
  final String notice;
  final String version;

  /// Trusted instead of the keys of real releases, for tests.
  final List<String> keys;

  /// Closes the app, so that the installer can replace it.
  final Future<void> Function() quit;

  UpdateStep step = UpdateStep.idle;

  /// The newer version, once one was found.
  Release? release;
  int downloaded = 0;
  String? error;

  Timer? _daily;
  HttpClient? _client;

  /// The running [install]. One that was cancelled may still be ending when the next one starts.
  Object? _install;
  bool _disposed = false;

  bool get busy =>
      step == UpdateStep.checking ||
      step == UpdateStep.downloading ||
      step == UpdateStep.installing;

  bool get automatic => _settings.get(_automatic);

  void setAutomatic(bool value) {
    _settings.set(_automatic, value);
    _checkDaily();
    notifyListeners();
  }

  void _checkDaily() {
    _daily?.cancel();
    if (!automatic) return;
    unawaited(check(quietly: true));
    _daily = Timer.periodic(const Duration(days: 1), (_) => check(quietly: true));
  }

  /// With [quietly], a computer without internet is not worth a message.
  Future<void> check({bool quietly = false}) async {
    if (busy) return;
    _show(UpdateStep.checking);
    try {
      final signed = await _get(notice, (answer) async {
        final bytes = BytesBuilder(copy: false);
        await for (final part in answer) {
          bytes.add(part);
          if (bytes.length > 1 << 20) throw const HttpException('The answer is too long');
        }
        return bytes.takeBytes();
      });
      release = await newerRelease(notice: signed, current: version, keys: keys);
      _show(release == null ? UpdateStep.upToDate : UpdateStep.available);
    } on Object catch (e) {
      // An update that was found earlier is still there.
      _show(
        release == null ? UpdateStep.idle : UpdateStep.available,
        error: quietly ? null : 'Could not check for updates: ${_describe(e)}',
      );
    }
  }

  /// Downloads the new version, starts its installer and closes the app. The installer waits for
  /// that, and opens the new version when it is done.
  Future<void> install() async {
    final release = this.release;
    if (busy || release == null) return;
    final install = _install = Object();
    downloaded = 0;
    _show(UpdateStep.downloading);
    try {
      await _dir.create(recursive: true);
      final file = File('${_dir.path}${Platform.pathSeparator}Music-Setup-${release.version}.exe');
      await _get(release.url, (answer) => _save(answer, file, release.size));
      await checkInstaller(path: file.path, release: release);
      if (_disposed || _install != install) return;
      _show(UpdateStep.installing);
      await Process.start(file.path, const [
        '/UPDATE',
        '/SILENT',
        '/NORESTART',
      ], mode: ProcessStartMode.detached);
      _settings.saveNow();
      await quit();
    } on Object catch (e) {
      if (_install != install) return;
      _show(UpdateStep.available, error: 'Could not update: ${_describe(e)}');
    }
  }

  void cancelDownload() {
    if (step != UpdateStep.downloading) return;
    _install = null;
    _show(UpdateStep.available);
    _client?.close(force: true);
  }

  Future<void> _save(Stream<List<int>> answer, File file, int size) async {
    final out = await file.open(mode: FileMode.write);
    try {
      var shown = 0;
      await for (final part in answer) {
        await out.writeFrom(part);
        downloaded += part.length;
        if (downloaded > size) throw const HttpException('The file is too long');
        // A hundred steps are enough for the eye.
        if (downloaded - shown > size ~/ 100) {
          shown = downloaded;
          notifyListeners();
        }
      }
    } finally {
      await out.close();
    }
  }

  Future<T> _get<T>(String url, Future<T> Function(Stream<List<int>> answer) read) async {
    final client = _client = HttpClient()
      ..connectionTimeout = const Duration(seconds: 20)
      // Dart would name itself and its version.
      ..userAgent = null;
    try {
      const silence = Duration(seconds: 30);
      final request = await client.getUrl(Uri.parse(url)).timeout(silence);
      final answer = await request.close().timeout(silence);
      if (answer.statusCode != HttpStatus.ok) {
        throw HttpException(
          answer.statusCode == HttpStatus.notFound
              ? 'nothing is published there yet'
              : 'the server has a problem (${answer.statusCode}). Try again later',
        );
      }
      return await read(answer.timeout(silence));
    } finally {
      client.close(force: true);
    }
  }

  /// The installer that has just made this version may still be running. Then the next start
  /// deletes it.
  Future<void> _deleteDownloads() async {
    try {
      if (_dir.existsSync()) await _dir.delete(recursive: true);
    } on FileSystemException {
      return;
    }
  }

  void _show(UpdateStep step, {String? error}) {
    this.step = step;
    this.error = error;
    notifyListeners();
  }

  static String _describe(Object e) => switch (e) {
    SocketException() || TimeoutException() => 'the server cannot be reached',
    HttpException(:final message) => message,
    _ => describeError(e),
  };

  static Future<void> _quit() => ServicesBinding.instance.exitApplication(AppExitType.required);

  @override
  void notifyListeners() {
    if (!_disposed) super.notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _daily?.cancel();
    _client?.close(force: true);
    super.dispose();
  }
}
