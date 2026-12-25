import 'dart:ui' show FramePhase;

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

class ScrollResult {
  const ScrollResult({
    required this.refreshRate,
    required this.frames,
    required this.missed,
    required this.slowestMs,
  });

  /// Works out missed frames from the vsync times of a continuous animation. If two frames are
  /// three refreshes apart, the two refreshes between them showed nothing new.
  factory ScrollResult.from(List<FrameTiming> timings, double refreshRate) {
    final interval = 1e6 / refreshRate;
    var missed = 0;
    var slowest = 0;
    for (var i = 1; i < timings.length; i++) {
      int start(int n) => timings[n].timestampInMicroseconds(FramePhase.vsyncStart);
      final gap = start(i) - start(i - 1);
      missed += (gap / interval).round().clamp(1, 1000) - 1;
      if (gap > slowest) slowest = gap;
    }
    return ScrollResult(
      refreshRate: refreshRate,
      frames: timings.length,
      missed: missed,
      slowestMs: slowest / 1000,
    );
  }

  final double refreshRate;
  final int frames;
  final int missed;
  final double slowestMs;

  double get missedPercent => frames + missed == 0 ? 0 : 100 * missed / (frames + missed);
  bool get passed => missedPercent < 1;
}

/// Scrolls the list the same way every time, so results can be compared between phones.
Future<ScrollResult> runScrollTest(ScrollController controller, double refreshRate) async {
  final timings = <FrameTiming>[];
  void record(List<FrameTiming> more) => timings.addAll(more);

  controller.jumpTo(0);
  await Future<void>.delayed(const Duration(milliseconds: 500));
  int frame() => SchedulerBinding.instance.platformDispatcher.frameData.frameNumber;
  SchedulerBinding.instance.addTimingsCallback(record);
  final first = frame();
  final end = controller.position.maxScrollExtent;
  double to(double pixels) => pixels.clamp(0, end);
  // Reading speed, then a hard fling, then the whole library in five seconds.
  await controller.animateTo(to(4000), duration: const Duration(seconds: 5), curve: Curves.linear);
  await controller.animateTo(to(54000), duration: const Duration(seconds: 5), curve: Curves.linear);
  await controller.animateTo(end, duration: const Duration(seconds: 5), curve: Curves.linear);
  final last = frame();
  // Timings arrive in batches, up to a second late.
  await Future<void>.delayed(const Duration(milliseconds: 1200));
  SchedulerBinding.instance.removeTimingsCallback(record);
  // Outside the animation nothing has to be drawn, so gaps there are not missed frames.
  final scrolling = timings.where((t) => t.frameNumber > first && t.frameNumber <= last);
  return ScrollResult.from(scrolling.toList(), refreshRate);
}
