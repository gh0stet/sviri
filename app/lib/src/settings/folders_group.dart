import 'package:material_ui/material_ui.dart';

import '../desktop/sidebar.dart' show pickFolder;
import '../library_model.dart';
import 'settings_page.dart';

/// The folders on a desktop that make up the library.
class FoldersGroup extends StatelessWidget {
  const FoldersGroup({super.key, required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: model,
    builder: (context, _) => SettingsGroup(
      title: 'Music folders',
      children: [
        for (final folder in model.folders)
          ListTile(
            leading: const Icon(Icons.folder_outlined),
            title: Text(folder),
            subtitle: model.unavailableFolders.contains(folder)
                ? const Text('Not connected')
                : null,
            trailing: IconButton(
              tooltip: 'Remove from the library. The files stay on your disk.',
              icon: const Icon(Icons.close),
              onPressed: () => model.removeFolder(folder),
            ),
          ),
        ListTile(
          leading: const Icon(Icons.add),
          title: const Text('Add a folder'),
          subtitle: Text(
            model.status ?? model.message ?? 'New and changed songs show up on their own',
          ),
          onTap: () => pickFolder(model),
        ),
      ],
    ),
  );
}
