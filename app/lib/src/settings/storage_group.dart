import 'dart:io';
import 'dart:isolate';

import 'package:material_ui/material_ui.dart';

import '../format.dart';
import 'settings_page.dart';

/// How much space the app takes.
class StorageGroup extends StatefulWidget {
  const StorageGroup({
    super.key,
    required this.dataDir,
    this.onOpenFolder,
    this.children = const [],
  });

  final String dataDir;

  /// Null where the user cannot look into the folder.
  final VoidCallback? onOpenFolder;

  /// What else there is on this device.
  final List<Widget> children;

  @override
  State<StorageGroup> createState() => _StorageGroupState();
}

class _StorageGroupState extends State<StorageGroup> {
  late final _size = folderSize('${widget.dataDir}/library');

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: 'Storage',
    children: [
      FutureBuilder(
        future: _size,
        builder: (context, size) => ListTile(
          title: const Text('Library'),
          subtitle: Text(
            [
              if (size.data case final bytes?) formatBytes(bytes),
              'Song list, playlists, play counts and small covers',
            ].join(' · '),
          ),
          trailing: widget.onOpenFolder == null
              ? null
              : TextButton(onPressed: widget.onOpenFolder, child: const Text('Open folder')),
        ),
      ),
      ...widget.children,
    ],
  );
}

/// Not on the thread of the UI, because there can be thousands of covers.
Future<int> folderSize(String path) => Isolate.run(() {
  final folder = Directory(path);
  if (!folder.existsSync()) return 0;
  var bytes = 0;
  for (final file in folder.listSync(recursive: true, followLinks: false)) {
    // The database deletes files of its own at any time. Those have size -1.
    if (file is File) bytes += file.statSync().size.clamp(0, 1 << 62);
  }
  return bytes;
});
