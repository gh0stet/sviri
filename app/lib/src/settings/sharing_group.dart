import 'package:material_ui/material_ui.dart';

import '../desktop/desktop_sync.dart';
import '../desktop/phones_dialog.dart';
import 'settings_page.dart';

/// Phones, on the computer.
class SharingGroup extends StatelessWidget {
  const SharingGroup({super.key, required this.sync});

  final DesktopSync sync;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: sync,
    builder: (context, _) => SettingsGroup(
      title: 'Phones',
      children: [
        SwitchListTile(
          title: const Text('Let my phones connect'),
          subtitle: Text(sync.error ?? 'Works on your home network while Music runs'),
          value: sync.on,
          onChanged: sync.setOn,
        ),
        ListTile(
          title: const Text('My phones'),
          subtitle: Text(switch (sync.phones.map((phone) => phone.name).join(', ')) {
            _ when !sync.running => 'Add and remove phones',
            '' => 'None yet',
            final names => names,
          }),
          onTap: () => PhonesDialog.show(context, sync),
        ),
      ],
    ),
  );
}
