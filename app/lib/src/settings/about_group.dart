import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../version.dart';
import 'settings_page.dart';

class AboutGroup extends StatelessWidget {
  const AboutGroup({super.key, required this.privacy});

  /// Everything that leaves this device.
  final String privacy;

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: 'Privacy and about',
    children: [
      ListTile(title: const Text('What leaves this device'), subtitle: Text(privacy)),
      const ListTile(title: Text('Version'), subtitle: Text(appVersion)),
      ListTile(
        title: const Text('Licenses'),
        subtitle: const Text('The open source software that Music is made with'),
        onTap: () {
          addPlayerLicenses();
          showLicensePage(
            context: context,
            applicationName: 'Music',
            applicationVersion: appVersion,
          );
        },
      ),
    ],
  );
}

bool _added = false;

/// The licenses of libmpv and what is in it. On Windows they are next to it in the program folder,
/// see `player/libmpv/build-windows.sh`.
void addPlayerLicenses({Directory? folder}) {
  if (_added) return;
  _added = true;
  final dir = folder ?? Directory('${File(Platform.resolvedExecutable).parent.path}/licenses');
  LicenseRegistry.addLicense(() async* {
    if (!dir.existsSync()) return;
    for (final file in dir.listSync().whereType<File>()) {
      final text = await file.readAsString();
      // "ffmpeg-COPYING.LGPLv2.1" belongs to ffmpeg.
      final name = file.uri.pathSegments.last.split(RegExp('-(?=[A-Z])')).first;
      yield LicenseEntryWithLineBreaks([name], text);
    }
  });
}
