function allCompleted(phase) {
  const targets = phase.phase.startsWith('B') || phase.phase.startsWith('S') ? 500 : 2;
  return phase.attempted > 0 && phase.attempted === phase.accepted && phase.accepted === phase.persisted
    && phase.accepted === phase.fullyDelivered && phase.recipientsExpected === phase.accepted * targets
    && phase.recipientsObserved === phase.recipientsExpected;
}

export function passesCapacityPhase(phase) {
  if (!allCompleted(phase)) return false;
  if (phase.phase === 'S-hot') {
    const inWindow = phase.auxiliary.inWindow;
    return phase.skippedSlots === 0 && phase.attempted === phase.windowMs * phase.targetTextPerSecond / 1000
      && allCompleted(phase.files) && phase.auxiliary.failures === 0 && phase.auxiliary.agentIncluded
      && inWindow?.GET > 0 && inWindow?.PUT > 0 && inWindow?.media > 0;
  }
  return phase.accepted >= 1000 && phase.acceptMs.p99 < 100 && phase.durableObservedMs.p99 <= 2000
    && phase.onlineTailMs.p99 <= (phase.phase.startsWith('B') ? 2000 : 500);
}
