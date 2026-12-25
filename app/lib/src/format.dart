/// `3:07` or `1:02:03`
String formatDuration(Duration d) {
  String two(int n) => n.toString().padLeft(2, '0');
  final (minutes, seconds) = (d.inMinutes % 60, two(d.inSeconds % 60));
  return d.inHours > 0 ? '${d.inHours}:${two(minutes)}:$seconds' : '$minutes:$seconds';
}

/// `40 s`, `24 min` or `1 h 5 min`
String formatPlayingTime(Duration d) {
  if (d.inSeconds < 60) return '${d.inSeconds} s';
  final minutes = (d.inSeconds / 60).round();
  return minutes < 60 ? '$minutes min' : '${minutes ~/ 60} h ${minutes % 60} min';
}

/// `820 KB`, `34 MB` or `1.2 GB`
String formatBytes(int bytes) => switch (bytes) {
  < 1000 * 1000 => '${(bytes / 1000).ceil()} KB',
  < 1000 * 1000 * 1000 => '${(bytes / 1000 / 1000).round()} MB',
  _ => '${(bytes / 1000 / 1000 / 1000).toStringAsFixed(1)} GB',
};

/// `just now`, `5 min ago`, `3 h ago` or `2 days ago`
String formatAge(Duration age) => switch (age) {
  Duration(inMinutes: < 1) => 'just now',
  Duration(inHours: < 1, :final inMinutes) => '$inMinutes min ago',
  Duration(inDays: < 1, :final inHours) => '$inHours h ago',
  Duration(inDays: 1) => 'yesterday',
  Duration(:final inDays) => '$inDays days ago',
};
