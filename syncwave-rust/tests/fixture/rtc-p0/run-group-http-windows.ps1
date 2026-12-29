param(
  [Parameter(Mandatory)][string]$ToolchainPath,
  [Parameter(Mandatory)][string]$EvidencePath,
  [string]$DesktopExecutable,
  [string]$ProtectedLiveKit,
  [string]$RustDesktopSfu,
  [ValidateSet('group', 'direct', 'healthy-direct', 'devices', 'device-switch', 'physical-audio', 'screen-share', 'turn-tls', 'turn-tls-untrusted', 'turn-tls-pinned', 'turn-udp-restart', 'turn-udp-weaknet', 'failover', 'failover-muted', 'failover-partition', 'drain', 'engine-rollback', 'summary')][string]$DesktopScenario = 'group',
  [string]$TurnCertificateDirectory,
  [ValidateRange(2000, 5000)][int]$TurnOutageMs = 2400,
  [ValidateRange(1, 2147483647)][int]$WeakTurnSeed = 41347,
  [ValidateSet('none','peer','certificate','isolated-renderer','application')][string]$WeakTurnWarmup = 'none',
  [switch]$WeakTurnNatRebind,
  [Alias('WeakTurnTrials')][ValidateRange(1, 1000)][int]$LatencyTrials,
  [switch]$LatencyVideoOnly,
  [ValidatePattern('^[1-9][0-9]*(,[1-9][0-9]*)*$')][string]$LatencyExpireAccessAfter,
  [ValidateRange(1, 300)][int]$CameraEnduranceCycles,
  [ValidateSet('Redis','JetStream','Gateway','RtcRouter')][string]$DependencyRestart,
  [string]$CandidateDriver,
  [string]$SignalRecoveryChromium,
  [string]$RustSfuBinary,
  [string]$RustSdkChromium,
  [string]$RustSfuWssCertificate,
  [switch]$RustSfuOpus,
  [switch]$RustSfuDataPolicy,
  [switch]$RustSfuVp8,
  [switch]$RustSfuSimulcast,
  [switch]$RustSfuAdaptive,
  [switch]$GoSfuAdaptiveReference,
  [switch]$GoSfuPartitionFirst,
  [switch]$GoSfuSendSideBwe,
  [switch]$RustSfuScreenShare,
  [switch]$RustSfuShareCoexist,
  [switch]$RustSfuSharePriority,
  [switch]$RustSfuIsolateSharePublisher,
  [ValidateRange(50,154)][int]$RustSfuShareEncoderProbeKbps,
  [ValidateRange(12,44)][int]$RustSfuCameraLowProbeKbps,
  [switch]$RustSfuCameraLow6fps,
  [switch]$RustSfuShareMotionProbe,
  [switch]$RustSfuShareSpeechProbe,
  [switch]$RustSfuShareOpus40ms,
  [ValidateSet('L1T1','L1T2')][string]$RustSfuShareScalabilityProbe,
  [switch]$RustSfuH264,
  [switch]$RustSfuH264Sps,
  [switch]$RustSfuH264AsymmetricHigh,
  [switch]$RustSfuH264MainSource,
  [string]$RustSfuPionHighPublisher,
  [switch]$RustSfuPionHighControl,
  [switch]$RustSfuRtx,
  [switch]$RustSfuRtxRetry,
  [ValidateSet('udp','tcp','tls')][string]$RustSfuTurn,
  [string]$RustSfuTurnArtifact,
  [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$RustSfuTurnArtifactSha256,
  [switch]$RustSfuIssuedTurn,
  [ValidateRange(1,2147483647)][int]$RustSfuWeakTurnSeed,
  [switch]$RustSfuTwcc,
  [switch]$RustSfuPacingTrace,
  [switch]$RustSfuRtcpReports,
  [ValidateSet('42001f/0','42001f/1','42e01f/0','42e01f/1','4d001f/0','4d001f/1','64001f/1')][string]$RustSfuH264Format = '42e01f/1',
  [switch]$RustSfuResume,
  [switch]$RustSfuIceRestart,
  [switch]$RustSfuFullReconnect,
  [switch]$RustSfuNodeCapacity,
  [switch]$RustSfuRefresh,
  [string]$RustRoomServiceProbe,
  [ValidateSet('protobuf','json')][string]$RustRoomServiceMute,
  [ValidateSet('protobuf','json')][string]$RustRoomServiceSubscriptions,
  [ValidateSet('protobuf','json')][string]$RustRoomServiceMetadata,
  [ValidateSet('protobuf','json')][string]$RustRoomServiceRemove,
  [ValidateSet('protobuf','json')][string]$RustRoomServiceParticipantUpdate,
  [switch]$LegacySignaling,
  [switch]$SummaryDelivery,
  [ValidateSet('JetStream','Redis')][string]$SummaryFault = 'JetStream',
  [string]$MediaLoadSources,
  [ValidateRange(1, 120)][int]$MediaLoadRooms,
  [ValidateSet('group', 'direct-audio', 'direct-video')][string]$MediaLoadProfile = 'group',
  [ValidatePattern('^\d{1,3},\d{1,3},\d{1,2}$')][string]$MediaLoadMix,
  [ValidateRange(1, 10000)][int]$MediaChurnRounds,
  [ValidateRange(0, 5000)][int]$MediaJoinRampMs,
  [ValidateRange(0, 5000)][int]$MediaPrepareBatchDelayMs,
  [switch]$MediaDeferPublish,
  [switch]$MediaGracefulLeave,
  [switch]$MediaRoomSourceClock,
  [switch]$MediaStaggerVoiceClocks,
  [switch]$MediaBalanceNodeProfiles,
  [switch]$MediaFixedOpusRtp,
  [ValidateRange(1, 16)][int]$MediaSourceClockSeats = 16,
  [ValidateRange(0, 1800)][int]$MediaPublishSpreadMs,
  [switch]$MediaSpreadRoomPublish,
  [ValidateRange(1, 16)][int]$MediaSeatJoinParallel = 1,
  [ValidateRange(1, 16)][int]$MediaSeatPublishParallel = 1,
  [ValidateRange(2, 16)][int]$MediaControlThreads,
  [ValidateRange(1, 15)][int]$MediaIdentityProcessThreads,
  [ValidateRange(1, 86460)][int]$MediaLoadSeconds = 3,
  [ValidateRange(1, 3600)][int]$MediaSoakSampleSeconds,
  [ValidateRange(0, 119)][int]$MediaSoakRetireRoom,
  [ValidateRange(1, 86459)][int]$MediaSoakRetireAfterWindows,
  [switch]$MediaSoakReplaceRoom,
  [ValidateRange(1, 32)][int]$MediaUdpSockets = 1,
  [ValidateRange(32, 1024)][int]$MediaIcePortsPerNode,
  [ValidateRange(1, 16)][int]$MediaLoadWorkers = 1,
  [ValidatePattern('^[A-Za-z0-9_][A-Za-z0-9_.-]*(?:@[A-Za-z0-9][A-Za-z0-9.-]*)?$')][string]$MediaLoadSshTarget,
  [string]$MediaLoadKnownHosts,
  [ValidatePattern('^[A-Za-z]:[\\/][^\r\n]+$')][string]$MediaLoadRemoteDriver,
  [ValidatePattern('^[A-Za-z]:[\\/][^\r\n]+$')][string]$MediaLoadRemoteSources,
  [ValidatePattern('^[A-Za-z]:[\\/][^\r\n]+$')][string]$MediaLoadRemoteLauncher,
  [ValidateRange(1024, 65535)][int]$MediaLoadRemoteFirstPort,
  [string]$MediaLoadNodeIPv4,
  [ValidateRange(1, 64)][int]$MediaNodeGoProcs,
  [ValidateRange(1, 64)][int]$MediaWorkerGoProcs,
  [ValidatePattern('^[0-9a-fA-F]+,[0-9a-fA-F]+$')][string]$MediaNodeCpuMasks,
  [switch]$MediaShareNodeCpuPool,
  [switch]$MediaShareWorkerCpuPool,
  [ValidatePattern('^[0-9a-fA-F]+$')][string]$MediaControlCpuMask,
  [ValidatePattern('^[0-9a-fA-F]+(,[0-9a-fA-F]+)*$')][string]$MediaWorkerCpuMasks,
  [switch]$MediaCapacityProfile,
  [switch]$MediaPartition,
  [switch]$MediaNodeExit,
  [switch]$ConcurrentMediaTakeover,
  [switch]$StandbyDrained,
  [switch]$AuthorityPostgresRestart,
  [switch]$AuthorityIdentityRestart,
  [switch]$RevokeBeforeIdentityRecovery,
  [switch]$AuthorityMediaPause,
  [switch]$PausedAuthorityPartition,
  [ValidateRange(10, 100000)][int]$ControlBudgetRounds,
  [switch]$ControlBudgetGroup,
  [switch]$ControlBudgetSparseHistory,
  [switch]$ControlBudgetSummary,
  [switch]$ControlBudgetBackupRestore,
  [switch]$ControlBudgetSqlTrace,
  [switch]$TakeoverSqlTrace,
  [switch]$MediaCallbackSqlTrace,
  [switch]$MediaExpiryBoundary
)

$ErrorActionPreference = 'Stop'
$mixedEngineScenario = $DesktopScenario -eq 'engine-rollback'
if ($mixedEngineScenario -and (!$DesktopExecutable -or !$ProtectedLiveKit -or !$RustDesktopSfu -or
    $RustSfuBinary -or $SignalRecoveryChromium -or $CandidateDriver)) {
  throw 'Desktop engine rollback requires both desktop SFU binaries and the packaged app'
}
if (!$mixedEngineScenario -and $RustDesktopSfu -and (!$DesktopExecutable -or $ProtectedLiveKit -or $RustSfuBinary -or
    $DesktopScenario -notin @('direct','screen-share','turn-tls','turn-tls-untrusted','turn-tls-pinned','failover','failover-muted','failover-partition','drain'))) {
  throw 'Rust desktop SFU requires a supported isolated desktop topology'
}
if ($DesktopScenario -eq 'failover-partition' -and !$RustDesktopSfu) { throw 'Live partition uses the isolated Rust desktop fixture' }
if ($DesktopScenario -eq 'turn-tls-pinned' -and !$RustDesktopSfu) { throw 'Leaf pin test requires the isolated Rust desktop relay' }
if ($RustSfuBinary -and (!$ProtectedLiveKit -or $DesktopExecutable -or $SignalRecoveryChromium -or
    $CandidateDriver -or $ControlBudgetRounds -or $SummaryDelivery -or $MediaPartition)) {
  throw 'Rust SFU preflight requires the protected Go reference in its own isolated topology'
}
if ($RustSdkChromium -and !$RustSfuBinary) { throw 'The R1 Chromium check requires the Rust SFU binary' }
if ($RustSfuWssCertificate -and !$RustSdkChromium) { throw 'The R1 WSS fixture requires real Chromium' }
if (($RustSfuOpus -or $RustSfuVp8 -or $RustSfuScreenShare -or $RustSfuH264) -and !$RustSfuWssCertificate) { throw 'The R1 media fixture requires the real WSS topology' }
if ($RustSfuDataPolicy -and (!$RustSfuOpus -or $RustSfuAdaptive -or $RustSfuNodeCapacity)) { throw 'The data policy comparison requires the two-peer Opus fixture on both engines' }
if (@(@($RustSfuVp8, $RustSfuScreenShare, $RustSfuH264) | Where-Object { $_ }).Count -gt 1) { throw 'Run each video comparison in its own fixture' }
if ($RustSfuSimulcast -and (!$RustSfuVp8 -or $RustSfuRtx -or $RustSfuWeakTurnSeed)) { throw 'The manual layer comparison requires the VP8 fixture with an unimpaired link' }
if ($RustSfuAdaptive -and (!$RustSfuOpus -or (!$RustSfuVp8 -and !$RustSfuSharePriority) -or !$RustSfuTwcc)) { throw 'The adaptive comparison requires Opus and either VP8 camera or dual-track share priority over shaped TURN' }
if ($RustSfuShareCoexist -and (!$RustSfuScreenShare -or !$RustSfuOpus)) { throw 'The coexistence comparison requires VP8 screen share and Opus' }
if ($RustSfuSharePriority -and (!$RustSfuShareCoexist -or !$RustSfuTwcc)) { throw 'Share priority requires coexistence and the seeded TURN/UDP feedback fixture' }
if ($RustSfuShareSpeechProbe -and !$RustSfuSharePriority) { throw 'The speech encoding probe requires the share priority fixture' }
if ($RustSfuShareOpus40ms -and !$RustSfuShareSpeechProbe) { throw 'The 40 ms Opus probe requires the speech encoding control' }
if ($RustSfuIsolateSharePublisher -and (!$RustSfuAdaptive -or !$RustSfuSharePriority)) { throw 'Publisher process isolation requires the three-seat share-priority fixture' }
if ($RustSfuShareEncoderProbeKbps -and (!$RustSfuSharePriority -or $RustSfuAdaptive)) { throw 'The encoder probe requires the two-peer share priority fixture' }
if ($RustSfuCameraLowProbeKbps -and !$RustSfuSharePriority) { throw 'The low camera encoding probe requires the share priority fixture' }
if ($RustSfuCameraLow6fps -and !$RustSfuCameraLowProbeKbps) { throw 'The 6 fps camera probe requires an explicit low layer bitrate' }
if ($RustSfuShareMotionProbe -and !$RustSfuSharePriority) { throw 'The content hint probe requires the share priority fixture' }
if ($RustSfuShareScalabilityProbe -and !$RustSfuSharePriority) { throw 'The scalability probe requires the share priority fixture' }
if ($GoSfuAdaptiveReference -and !$RustSfuAdaptive) { throw 'The Go reference requires the three-peer adaptive fixture' }
if ($GoSfuPartitionFirst -and (!$GoSfuAdaptiveReference -or !$RustSfuSharePriority -or
    (Split-Path -Leaf $ProtectedLiveKit) -ne 'rtc-livekit-egress-trace.exe')) {
    throw 'Partition-first requires the three-peer Go share fixture with actual egress tracing'
}
if ($GoSfuSendSideBwe -and !$GoSfuAdaptiveReference) { throw 'The Go send-side experiment requires the Go reference mode' }
if ($PSBoundParameters.ContainsKey('RustSfuH264Format') -and !$RustSfuH264) { throw 'The H.264 format requires the H.264 SDK comparison' }
if ($RustSfuH264Sps -and !$RustSfuH264) { throw 'The SPS probe requires the H.264 SDK comparison' }
if ($RustSfuH264AsymmetricHigh -and (!$RustSfuH264Sps -or $RustSfuH264Format -ne '64001f/1')) { throw 'The asymmetric High probe requires SPS evidence and High mode 1 receiving' }
if ($RustSfuH264MainSource -and (!$RustSfuH264Sps -or $RustSfuH264Format -notin '4d001f/0','4d001f/1')) { throw 'The WebCodecs Main source requires SPS evidence and Main receiving' }
if ($RustSfuPionHighPublisher -and (!$RustSfuH264Sps -or $RustSfuH264Format -ne '64001f/1' -or $RustSfuH264AsymmetricHigh)) { throw 'The Pion High probe requires the High Chromium receiver and SPS evidence' }
if ($RustSfuPionHighControl -and !$RustSfuPionHighPublisher) { throw 'The symmetric control requires the native publisher fixture' }
if ($RustSfuRtx -and ((!$RustSfuVp8 -and !$RustSfuH264) -or !$RustSfuOpus)) { throw 'The RTX SDK comparison requires VP8 or H.264 plus Opus' }
if ($RustSfuRtxRetry -and !$RustSfuRtx) { throw 'The retry probe requires the direct RTX loss fixture' }
if ($RustSfuTurn -and (!$RustSfuWssCertificate -or !$RustSfuOpus -or $RustSfuRtx)) { throw 'The R1 TURN comparison requires WSS and Opus, and uses its own relay' }
if ($RustSfuTurnArtifact -or $RustSfuTurnArtifactSha256) {
  if (!$RustSfuTurn -or !$RustSfuTurnArtifact -or !$RustSfuTurnArtifactSha256) {
    throw 'A pinned R1 TURN artifact requires a relay transport, file and SHA-256'
  }
  $RustSfuTurnArtifact = (Resolve-Path -LiteralPath $RustSfuTurnArtifact).Path
  if ((Get-FileHash -LiteralPath $RustSfuTurnArtifact).Hash -ne $RustSfuTurnArtifactSha256) {
    throw 'R1 TURN artifact does not match the recorded SHA-256'
  }
}
if ($RustSfuIssuedTurn -and (!$RustSfuBinary -or $RustSfuTurn -ne 'tls' -or !$RustSfuVp8 -or !$RustSfuResume)) {
  throw 'Issued TURN verification requires the isolated TLS audio/video and resume fixture'
}
if ($RustSfuWeakTurnSeed -and ($RustSfuTurn -ne 'udp' -or (!$RustSfuVp8 -and !$RustSfuH264 -and !$RustSfuScreenShare))) { throw 'The R1 weak link requires TURN/UDP and an actual video publication' }
if (($RustSfuTwcc -or $RustSfuRtcpReports) -and !$RustSfuWeakTurnSeed) { throw 'The R1 feedback observer requires the shaped TURN/UDP path' }
if ($RustSfuPacingTrace -and !$RustSfuTwcc) { throw 'The R1 pacing trace requires actual TWCC feedback' }
if ($RustSfuResume -and !$RustSfuOpus) { throw 'The same-SID resume check requires the two active Opus publications' }
if ($RustSfuIceRestart -and (!$RustSfuResume -or !$RustSfuVp8)) { throw 'The SDK ICE restart probe requires the active Opus and VP8 same-SID fixture' }
if ($RustSfuFullReconnect -and (!$RustSfuOpus -or !$RustSfuVp8 -or $RustSfuAdaptive -or $RustSfuNodeCapacity -or
    $RustSfuRtx -or $RustSfuSimulcast -or $RustRoomServiceProbe)) {
  throw 'The full reconnect probe requires the standard two-seat Opus and VP8 fixture'
}
if ($RustSfuNodeCapacity -and (!$RustSfuOpus -or !$RustSfuWssCertificate -or $RustSfuAdaptive -or $RustSfuTurn)) {
  throw 'The node capacity fixture requires isolated direct WSS with live Opus'
}
if ($RustSfuRefresh -and !$RustSfuResume) { throw 'The real refresh check requires the same-SID resume fixture' }
if ($RustRoomServiceProbe -and !$RustSfuOpus) { throw 'The RoomService probe requires real active Opus publications' }
if ($RustRoomServiceMute -and (!$RustRoomServiceProbe -or !$RustSfuWssCertificate)) { throw 'RoomService mute requires the official client and real WSS fixture' }
if ($RustRoomServiceSubscriptions -and (!$RustRoomServiceProbe -or !$RustSfuWssCertificate -or $RustRoomServiceMute)) { throw 'RoomService subscriptions require their own official client and real WSS fixture' }
if ($RustRoomServiceMetadata -and (!$RustRoomServiceProbe -or !$RustSfuWssCertificate -or $RustRoomServiceMute -or $RustRoomServiceSubscriptions)) {
  throw 'RoomService metadata requires its own official client and real WSS fixture'
}
if ($RustRoomServiceRemove -and (!$RustRoomServiceProbe -or !$RustSfuWssCertificate -or $RustRoomServiceMute -or $RustRoomServiceSubscriptions -or $RustRoomServiceMetadata)) {
  throw 'RoomService removal requires its own official client and real WSS fixture'
}
if ($RustRoomServiceParticipantUpdate -and (!$RustRoomServiceProbe -or !$RustSfuWssCertificate -or $RustRoomServiceMute -or
    $RustRoomServiceSubscriptions -or $RustRoomServiceMetadata -or $RustRoomServiceRemove)) {
  throw 'RoomService participant update requires its own official client and real WSS fixture'
}
$summaryDesktop = $DesktopScenario -eq 'summary'
if ($summaryDesktop -and !$DesktopExecutable) { throw 'The desktop summary scenario requires a packaged app' }
$summaryPipeline = $SummaryDelivery -or $summaryDesktop -or $ControlBudgetSummary -or $ControlBudgetBackupRestore
if ($SummaryDelivery -and ($DesktopExecutable -or $ProtectedLiveKit -or $ControlBudgetRounds)) {
  throw 'The RTC summary delivery fixture uses an isolated control and message topology'
}
if ($ControlBudgetRounds -and ($DesktopExecutable -or $CandidateDriver -or $SignalRecoveryChromium -or $MediaPartition)) {
  throw 'The isolated control budget runs separately from desktop or media scenarios'
}
if (($ControlBudgetGroup -or $ControlBudgetSparseHistory -or $ControlBudgetSqlTrace) -and !$ControlBudgetRounds) { throw 'Control budget modes require a round count' }
if ($ControlBudgetSummary -and (!$ControlBudgetRounds -or $ControlBudgetSparseHistory -or $ControlBudgetBackupRestore)) {
  throw 'The summary workload requires the regular control benchmark'
}
if ($TakeoverSqlTrace -and !$MediaNodeExit) { throw 'Takeover SQL traces require the media-node-exit scenario' }
if ($MediaCallbackSqlTrace -and (!$ProtectedLiveKit -or !$CandidateDriver -or $DesktopExecutable -or
    $MediaLoadSources -or $MediaPartition -or $MediaNodeExit -or $AuthorityMediaPause -or
    $AuthorityIdentityRestart -or $AuthorityPostgresRestart)) {
  throw 'Media callback SQL tracing uses the isolated real-node command and callback fixture'
}
if ($MediaExpiryBoundary -and ($DesktopExecutable -or $CandidateDriver -or $ControlBudgetRounds -or $SummaryDelivery -or $SignalRecoveryChromium -or $RustSfuBinary)) {
  throw 'MediaExpiryBoundary uses the isolated HTTP call-command fixture'
}
$traceEnabled = $ControlBudgetSqlTrace -or $TakeoverSqlTrace -or $MediaCallbackSqlTrace
if ($ControlBudgetGroup -and $ControlBudgetSparseHistory) { throw 'Group commands and sparse history have separate measurement windows' }
if ($ControlBudgetBackupRestore -and !$ControlBudgetGroup) { throw 'Backup rehearsal requires the group HTTP workload' }
if ($DependencyRestart -and (!$DesktopExecutable -or $DesktopScenario -ne 'direct')) {
  throw 'Dependency restart requires the isolated direct-call Windows desktop scenario'
}
if ($AuthorityPostgresRestart -and (!$CandidateDriver -or $MediaPartition -or $MediaNodeExit -or $MediaLoadSources -or $AuthorityIdentityRestart)) {
  throw 'PostgreSQL restart requires the isolated two-node authority driver in its own run'
}
if ($MediaNodeExit -and (!$CandidateDriver -or $MediaPartition -or $MediaLoadSources)) {
  throw 'Media node exit requires the isolated two-node authority driver in its own run'
}
if ($ConcurrentMediaTakeover -and !$MediaNodeExit) { throw 'Concurrent takeover requires the media-node-exit scenario' }
if ($StandbyDrained -and !$MediaNodeExit) { throw 'StandbyDrained requires the media-node-exit scenario' }
if ($AuthorityIdentityRestart -and (!$CandidateDriver -or $MediaPartition -or $MediaNodeExit -or $MediaLoadSources)) {
  throw 'Identity restart requires the isolated two-node authority driver in its own run'
}
if ($RevokeBeforeIdentityRecovery -and !$AuthorityIdentityRestart) { throw 'This revocation requires the actual Identity restart scenario' }
if ($AuthorityMediaPause -and (!$CandidateDriver -or $MediaPartition -or $MediaNodeExit -or $MediaLoadSources -or $AuthorityIdentityRestart -or $AuthorityPostgresRestart)) {
  throw 'Media pause requires an isolated Windows candidate driver run'
}
if ($PausedAuthorityPartition -and !$AuthorityMediaPause) { throw 'The paused authority cut requires the media pause fixture' }
if ($MediaLoadMix) {
  $audioRooms,$videoRooms,$groupRooms = $MediaLoadMix.Split(',') | ForEach-Object { [int]$_ }
  if ($audioRooms -lt 1 -or $videoRooms -lt 1 -or $groupRooms -lt 1 -or $audioRooms+$videoRooms -gt 100 -or $groupRooms -gt 20) {
    throw 'MediaLoadMix expects positive audio/video/group room counts, with at most 100 direct calls and 20 groups'
  }
  if ($PSBoundParameters.ContainsKey('MediaLoadRooms') -or $PSBoundParameters.ContainsKey('MediaLoadProfile')) {
    throw 'MediaLoadMix supplies its own room counts and profiles'
  }
  $MediaLoadRooms = $audioRooms + $videoRooms + $groupRooms
}
if ($MediaLoadMix -and !$MediaChurnRounds) { throw 'MediaLoadMix requires MediaChurnRounds' }
if ($MediaChurnRounds -and !$MediaLoadRooms) { throw 'MediaChurnRounds requires MediaLoadMix or MediaLoadRooms' }
if ($MediaJoinRampMs -and !$MediaChurnRounds) { throw 'MediaJoinRampMs requires the call lifecycle fixture' }
if ($MediaPrepareBatchDelayMs -and !$MediaChurnRounds) { throw 'MediaPrepareBatchDelayMs requires the call lifecycle fixture' }
if ($MediaDeferPublish -and !$MediaChurnRounds) { throw 'MediaDeferPublish requires the call lifecycle fixture' }
if ($MediaGracefulLeave -and !$MediaChurnRounds) { throw 'MediaGracefulLeave requires the call lifecycle fixture' }
if ($MediaRoomSourceClock -and !$MediaLoadRooms) { throw 'MediaRoomSourceClock requires a concurrent media load' }
if ($MediaStaggerVoiceClocks -and !$MediaRoomSourceClock) { throw 'Staggered voice clocks require MediaRoomSourceClock' }
if ($MediaBalanceNodeProfiles -and !$MediaLoadMix) { throw 'Profile balance requires the mixed lifecycle fixture' }
if ($PSBoundParameters.ContainsKey('MediaSourceClockSeats') -and !$MediaRoomSourceClock) { throw 'MediaSourceClockSeats requires MediaRoomSourceClock' }
if ($MediaPublishSpreadMs -and !$MediaDeferPublish) { throw 'MediaPublishSpreadMs requires the separate publication barrier' }
if ($MediaSpreadRoomPublish -and (!$MediaDeferPublish -or !$MediaPublishSpreadMs)) {
  throw 'Room publication spread requires a positive staged publication window'
}
if ($MediaSeatJoinParallel -gt 1 -and !$MediaChurnRounds) { throw 'MediaSeatJoinParallel requires the call lifecycle fixture' }
if ($MediaSeatPublishParallel -gt 1 -and !$MediaChurnRounds) { throw 'MediaSeatPublishParallel requires the call lifecycle fixture' }
if ($MediaControlThreads -and !$MediaLoadRooms) { throw 'MediaControlThreads requires a concurrent media load' }
if ($MediaIdentityProcessThreads -and (!$MediaLoadRooms -or $MediaIdentityProcessThreads -ge $MediaControlThreads)) {
  throw 'MediaIdentityProcessThreads requires a concurrent load and leaves at least one control worker'
}
$env:SYNCWAVE_RTC_MEDIA_IDENTITY_PROCESS_THREADS = if ($MediaIdentityProcessThreads) { [string]$MediaIdentityProcessThreads } else { $null }
if ($MediaChurnRounds -gt 1 -and $MediaCapacityProfile) { throw 'One-shot CPU profiling uses a single capacity window' }
if ($MediaLoadRooms -and !$MediaLoadSources) { throw 'Concurrent media rooms require a prepared source directory' }
if ($MediaSoakSampleSeconds -and (!$MediaChurnRounds -or $MediaLoadSeconds % $MediaSoakSampleSeconds -ne 0)) {
  throw 'Soak sampling requires the call lifecycle fixture and samples that divide the observation window'
}
$soakRetirementRequested = $PSBoundParameters.ContainsKey('MediaSoakRetireRoom') -or $PSBoundParameters.ContainsKey('MediaSoakRetireAfterWindows')
if ($soakRetirementRequested -and (!$PSBoundParameters.ContainsKey('MediaSoakRetireRoom') -or !$MediaSoakRetireAfterWindows -or
    !$MediaSoakSampleSeconds -or !$MediaGracefulLeave -or $MediaSoakRetireRoom -ge $MediaLoadRooms -or
    $MediaSoakRetireAfterWindows -ge ($MediaLoadSeconds / $MediaSoakSampleSeconds))) {
  throw 'Planned room retirement requires a specific room, a nonterminal observed soak window and graceful leave'
}
if ($MediaSoakReplaceRoom -and (!$soakRetirementRequested -or $MediaLoadSshTarget)) {
  throw 'MediaSoakReplaceRoom requires a planned retirement and uses the local worker transport'
}
if ($MediaLoadWorkers -gt 1 -and $MediaLoadWorkers -gt $MediaLoadRooms) { throw 'Media load workers require at least one room each' }
if ($MediaFixedOpusRtp -and !$MediaLoadRooms) { throw 'Fixed Opus RTP requires a media load' }
if ($MediaIcePortsPerNode -and (!$MediaLoadRooms -or $PSBoundParameters.ContainsKey('MediaUdpSockets'))) {
  throw 'Dedicated ICE ports require a media load and replace the UDP mux socket option'
}
if ($MediaNodeCpuMasks -or $MediaWorkerCpuMasks -or $MediaControlCpuMask -or $MediaShareNodeCpuPool -or $MediaShareWorkerCpuPool) {
  if (!$MediaNodeCpuMasks -or !$MediaWorkerCpuMasks -or !$MediaLoadRooms -or $MediaLoadSshTarget -or
      $MediaSoakReplaceRoom -or $MediaWorkerCpuMasks.Split(',').Count -ne $MediaLoadWorkers) {
    throw 'CPU isolation requires masks for the two local SFUs and each fixed local load worker'
  }
}
if ($MediaShareWorkerCpuPool -and $MediaLoadWorkers -lt 2) { throw 'Shared load CPU pool requires at least two workers' }
if ($MediaLoadSshTarget -or $MediaLoadKnownHosts -or $MediaLoadRemoteDriver -or $MediaLoadRemoteSources -or $MediaLoadRemoteLauncher -or
    $MediaLoadRemoteFirstPort -or $MediaLoadNodeIPv4) {
  if (!$MediaLoadRooms -or !$MediaLoadSshTarget -or !$MediaLoadKnownHosts -or !$MediaLoadRemoteDriver -or
      !$MediaLoadRemoteSources -or !$MediaLoadRemoteLauncher -or !$MediaLoadRemoteFirstPort -or !$MediaLoadNodeIPv4) {
    throw 'Independent load requires the SSH target, pinned host key file, remote launcher/driver/sources, loopback tunnel port start and local media IPv4'
  }
  if ($MediaLoadRemoteFirstPort + 2 * $MediaLoadWorkers - 1 -gt 65535) { throw 'Remote tunnel port range exceeds 65535' }
  $mediaIp = [Net.IPAddress]::Parse($MediaLoadNodeIPv4)
  if ($mediaIp.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork -or [Net.IPAddress]::IsLoopback($mediaIp) -or
      !(Get-NetIPAddress -AddressFamily IPv4 -IPAddress $mediaIp.ToString() -ErrorAction SilentlyContinue)) {
    throw 'MediaLoadNodeIPv4 must identify a configured non-loopback IPv4 on the media host'
  }
  $MediaLoadNodeIPv4 = $mediaIp.ToString()
  $MediaLoadKnownHosts = (Resolve-Path -LiteralPath $MediaLoadKnownHosts).Path
  if (!(Test-Path -LiteralPath $MediaLoadKnownHosts -PathType Leaf) -or $MediaLoadKnownHosts.Contains('"')) {
    throw 'MediaLoadKnownHosts must be a readable pinned host key file'
  }
  $mediaSsh = (Get-Command ssh.exe -CommandType Application).Source
}
if (($MediaNodeGoProcs -or $MediaWorkerGoProcs) -and !$MediaLoadRooms) { throw 'Use Go process budgets with the concurrent media fixture' }
if ($MediaCapacityProfile -and (!$MediaLoadRooms -or $MediaLoadSeconds -lt 3 -or
    (Split-Path -Leaf $ProtectedLiveKit) -notin @('rtc-livekit-capacity-profile.exe', 'rtc-livekit-capacity-egress-queue.exe'))) {
  throw 'Capacity profiling requires the diagnostic media binary and a concurrent observation of at least 3 seconds'
}
if ($MediaLoadSources) {
  if (!$CandidateDriver -or $MediaPartition) { throw 'Full-room media requires the protected candidate driver in a healthy topology' }
  $MediaLoadSources = (Resolve-Path -LiteralPath $MediaLoadSources).Path
  $mediaManifest = Get-Content -Raw -LiteralPath (Join-Path $MediaLoadSources 'manifest.json') | ConvertFrom-Json
  foreach ($file in 'voice.json','camera-360p.json','screen-720p.json') {
    $entries = @($mediaManifest.fixtures | Where-Object file -CEQ $file)
    $hash = (Get-FileHash -LiteralPath (Join-Path $MediaLoadSources $file)).Hash
    if ($entries.Count -ne 1 -or $entries[0].sha256 -ne $hash) { throw "Media fixture hash mismatch for $file" }
  }
}
if ($CandidateDriver) {
  if ($DesktopExecutable -or !$ProtectedLiveKit) { throw 'The two-node authority probe requires its protected LiveKit binary and runs without the desktop app' }
  $CandidateDriver = (Resolve-Path -LiteralPath $CandidateDriver).Path
} elseif ($SignalRecoveryChromium) {
  if (!$ProtectedLiveKit -or $DesktopExecutable) { throw 'SDK recovery requires its protected LiveKit binary and runs without the desktop app' }
  $SignalRecoveryChromium = (Resolve-Path -LiteralPath $SignalRecoveryChromium).Path
} elseif ($RustSfuBinary) {
  $RustSfuBinary = (Resolve-Path -LiteralPath $RustSfuBinary).Path
} elseif ($MediaPartition) {
  throw 'MediaPartition requires the two-node authority probe'
} elseif ([bool]$DesktopExecutable -ne ([bool]$ProtectedLiveKit -or [bool]$RustDesktopSfu)) {
  throw 'Desktop media requires both the packaged app and the selected SFU binary'
}
if ($SignalRecoveryChromium -and ($CandidateDriver -or $MediaPartition)) { throw 'SDK recovery runs in its own isolated topology' }
if ($LegacySignaling -and !$SignalRecoveryChromium) { throw 'LegacySignaling requires the SDK recovery probe' }
if ($ProtectedLiveKit) { $ProtectedLiveKit = (Resolve-Path -LiteralPath $ProtectedLiveKit).Path }
if ($RustDesktopSfu) { $RustDesktopSfu = (Resolve-Path -LiteralPath $RustDesktopSfu).Path }
if ($DesktopExecutable) { $DesktopExecutable = (Resolve-Path -LiteralPath $DesktopExecutable).Path }
if ($DesktopScenario -in @('failover','failover-muted') -and !$DesktopExecutable) { throw 'Desktop failover requires a packaged app' }
$failoverScenario = $DesktopScenario -in @('failover','failover-muted','failover-partition')
$drainScenario = $DesktopScenario -in @('drain','engine-rollback')
if ($drainScenario -and !$DesktopExecutable) { throw 'Desktop drain requires a packaged app' }
$native = (Resolve-Path -LiteralPath $ToolchainPath).Path
$turnMode = if ($DesktopScenario -eq 'turn-tls-pinned') { 'turn-tls' } elseif ($DesktopScenario -in @('turn-tls','turn-tls-untrusted')) { $DesktopScenario } else { '' }
$rustDesktopTurn = $RustDesktopSfu -and $turnMode
$turnRestartScenario = $DesktopScenario -eq 'turn-udp-restart'
$weakTurnScenario = $DesktopScenario -eq 'turn-udp-weaknet'
$healthyDirectScenario = $DesktopScenario -eq 'healthy-direct'
if (($turnRestartScenario -or $weakTurnScenario) -and !$DesktopExecutable) { throw 'Standalone TURN scenarios require the packaged desktop fixture' }
if ($PSBoundParameters.ContainsKey('TurnOutageMs') -and !$turnRestartScenario) { throw 'TurnOutageMs requires the TURN restart fixture' }
if ($PSBoundParameters.ContainsKey('WeakTurnSeed') -and !$weakTurnScenario) { throw 'WeakTurnSeed requires the restricted UDP TURN fixture' }
if ($PSBoundParameters.ContainsKey('WeakTurnWarmup') -and !$weakTurnScenario) { throw 'WeakTurnWarmup requires the restricted UDP TURN fixture' }
if ($LatencyTrials -and !$weakTurnScenario -and !$healthyDirectScenario) { throw 'LatencyTrials requires the weak TURN or healthy direct fixture' }
if ($LatencyVideoOnly -and !$LatencyTrials) { throw 'LatencyVideoOnly requires a scheduled diagnostic trial count' }
if ($LatencyExpireAccessAfter) {
  $expiryTrials = @($LatencyExpireAccessAfter.Split(',') | ForEach-Object { [int]$_ })
  if (!$LatencyVideoOnly -or !$LatencyTrials -or @($expiryTrials | Sort-Object -Unique).Count -ne $expiryTrials.Count -or
      ($expiryTrials | Where-Object { $_ -ge $LatencyTrials })) { throw 'Access expiry requires distinct nonterminal video diagnostic trials' }
}
if ($CameraEnduranceCycles -and (!$weakTurnScenario -or $LatencyTrials)) { throw 'CameraEnduranceCycles uses the sustained weak TURN video call fixture' }
if ($WeakTurnNatRebind -and (!$weakTurnScenario -or $LatencyTrials -or $CameraEnduranceCycles)) { throw 'WeakTurnNatRebind uses the dedicated weak TURN video call fixture' }
if ($healthyDirectScenario -and (!$DesktopExecutable -or !$LatencyTrials -or
    (Split-Path -Leaf $ProtectedLiveKit) -ne 'rtc-livekit-direct-delay.exe')) {
  throw 'Healthy direct latency requires the packaged desktop and ingress-delay fixture binary'
}
if ($turnMode) {
  if (!$DesktopExecutable -or !$TurnCertificateDirectory) { throw 'TURN/TLS scenarios require the desktop package and fixture certificate directory' }
  $TurnCertificateDirectory = (Resolve-Path -LiteralPath $TurnCertificateDirectory).Path
  foreach ($name in 'root.pem','turn.pem','turn-key.pem') {
    if (!(Test-Path -LiteralPath (Join-Path $TurnCertificateDirectory $name) -PathType Leaf)) { throw "Missing TURN/TLS fixture file $name" }
  }
}
$rustBin = Join-Path $native 'rustup\toolchains\1.93.0-x86_64-pc-windows-gnu\bin'
$pgBin = Join-Path $native 'pg17\pgsql\bin'
$redisBin = Join-Path $native 'native-assets\redis\Redis-7.4.7-Windows-x64-msys2'
$work = Join-Path $native ('rtc-group-fixture-' + [Guid]::NewGuid().ToString('N').Substring(0, 10))
$desktopTemp = [IO.Path]::GetTempPath()
$evidence = [IO.Path]::GetFullPath($EvidencePath)
Push-Location (Join-Path $PSScriptRoot '../../..')
New-Item -ItemType Directory -Path $work,$evidence -Force | Out-Null
$env:CARGO_HOME = Join-Path $native 'cargo'
$env:CARGO_TARGET_DIR = Join-Path $native 'check-target'
$env:RUSTC = Join-Path $rustBin 'rustc.exe'
# GCC subprocesses need the UCRT runtime DLLs before the Rust toolchain's copies.
$env:Path = "C:\msys64\ucrt64\bin;$rustBin;$pgBin;$redisBin;" + $env:Path
$env:TEMP = $work
$env:TMP = $work
function Invoke-Check([string]$tool, [string[]]$argsList, [string]$log) {
  & $tool @argsList *> (Join-Path $evidence $log)
  if ($LASTEXITCODE -ne 0) {
    Get-Content -LiteralPath (Join-Path $evidence $log) -Tail 20 | Write-Host
    throw "$tool failed with $LASTEXITCODE"
  }
}
function Free-Port {
  $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
  try { $listener.Start(); return $listener.LocalEndpoint.Port } finally { $listener.Stop() }
}
function Await-Port([int]$port, [Diagnostics.Process]$process) {
  for ($i = 0; $i -lt 80; $i++) {
    if ($process.HasExited) { throw "Fixture process $($process.Id) exited with $($process.ExitCode)" }
    $socket = [Net.Sockets.TcpClient]::new()
    try { $socket.Connect('127.0.0.1', $port); return } catch { Start-Sleep -Milliseconds 100 } finally { $socket.Dispose() }
  }
  throw "Fixture port $port did not open"
}
function Secret { [Guid]::NewGuid().ToString('N') + [Guid]::NewGuid().ToString('N') }
$pgPort = Free-Port
$redisPort = Free-Port
$natsPort = Free-Port
$pgData = Join-Path $work 'pgdata'
$redisAcl = Join-Path $work 'redis.acl'
$natsConfig = Join-Path $work 'nats.conf'
$healthRedis = Secret
$identityRedis = Secret
$collaborationRedis = Secret
$healthNats = Secret
$messageNats = Secret
$identityRuntime = Secret
$collaborationRuntime = Secret
$identityMigrate = Secret
$collaborationMigrate = Secret
$testExit = 1
$services = @()
$desktopJob = $null
$dependencyJob = $null
$resourceJob = $null
$testArguments = @('test','--locked','--offline','-p','syncwave-collaboration','--features','integration','--test','rtc_lease_integration')
if ($ControlBudgetRounds -or $MediaLoadRooms) { $testArguments += '--release' }
$testArguments += @('--','--exact','rtc_leases_follow_authoritative_room_seat_node_and_identity','--nocapture')
@(
  "started_utc=$([DateTimeOffset]::UtcNow.ToString('o'))"
  "git_head=$(git rev-parse HEAD)"
  'shell=Windows PowerShell; Rust=1.93.0 x86_64-pc-windows-gnu; PostgreSQL=17.12; Redis=7.4.7; NATS=2.11.8'
  "node=$(node --version)"
  "postgres_port=$pgPort redis_port=$redisPort nats_port=$natsPort"
  "cargo $($testArguments -join ' ')"
) | Set-Content -LiteralPath (Join-Path $evidence 'environment.txt')
foreach ($source in @(
  'services/collaboration/src/rtc_commands/group.rs',
  'services/collaboration/src/rtc_commands.rs',
  'services/collaboration/src/rtc_reads.rs',
  'services/collaboration/tests/rtc_lease_integration.rs',
  'services/collaboration/tests/rtc_fixture/group_call.rs',
  'services/collaboration/tests/rtc_fixture/command_budget.rs',
  'services/collaboration/tests/rtc_fixture/sparse_history_budget.rs',
  'services/collaboration/tests/rtc_fixture/publish_quota.rs',
  'services/collaboration/tests/rtc_fixture/media_capacity.rs',
  'services/collaboration/tests/rtc_fixture/media_cpu_affinity.rs',
  'services/collaboration/tests/rtc_fixture/media_soak_handoff.rs',
  'services/collaboration/tests/rtc_fixture/realtime.rs',
  '../syncwave-web/tests/rtc-audio-real.e2e.mjs'
)) {
  "$source sha256=$((Get-FileHash -LiteralPath $source).Hash)" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
}
Set-Content -LiteralPath (Join-Path $work 'pg.pass') (Secret) -Encoding ascii
try {
  Invoke-Check 'initdb.exe' @('-D',$pgData,'-U','fixture_admin','--auth-local=trust','--auth-host=scram-sha-256',('--pwfile=' + (Join-Path $work 'pg.pass'))) 'initdb.log'
  $postgresArguments = @('-D',$pgData,'-h','127.0.0.1','-p',$pgPort)
  if ($traceEnabled) {
    $postgresArguments += @('-c','shared_preload_libraries=pg_stat_statements,auto_explain',
      '-c','logging_collector=on','-c','log_destination=jsonlog','-c','lc_messages=C')
  } elseif ($ControlBudgetRounds) {
    $postgresArguments += @('-c','shared_preload_libraries=pg_stat_statements')
  }
  $services += Start-Process postgres.exe -ArgumentList $postgresArguments -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $evidence 'postgres.log') -RedirectStandardError (Join-Path $evidence 'postgres-errors.log')
  Await-Port $pgPort $services[-1]
  $redisRules = @('user default reset off',
  "user health on >$healthRedis -@all +ping",
  "user identity on >$identityRedis ~syncwave:identity:* -@all +ping +set +getdel +ttl",
  "user collaboration on >$collaborationRedis ~syncwave:message:* -@all +ping +get +set +del +exists +expire +pexpire +ttl +pttl +incr +eval +evalsha +mget +setnx +hget +hset +hdel +hgetall +hmget")
  $natsRoles = ''
  if ($summaryPipeline) {
    $seqNats = Secret
    $persistNats = Secret
    $seqPublish = '["events.message.to_push.>","events.message.to_persist.>","events.message.dlq.seq.>","$JS.API.INFO","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_TO_REDIS","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_TO_PUSH","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_TO_PERSIST","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_DLQ","$JS.API.CONSUMER.INFO.SYNCWAVE_MESSAGE_TO_REDIS.>","$JS.API.CONSUMER.MSG.NEXT.SYNCWAVE_MESSAGE_TO_REDIS.>","$JS.ACK.SYNCWAVE_MESSAGE_TO_REDIS.>","$JS.API.CONSUMER.INFO.SYNCWAVE_MESSAGE_TO_PUSH.>","$JS.API.CONSUMER.INFO.SYNCWAVE_MESSAGE_TO_PERSIST.>"]'
    $persistPublish = '["events.message.dlq.persist.>","$JS.API.INFO","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_TO_PERSIST","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_DLQ","$JS.API.STREAM.MSG.GET.SYNCWAVE_MESSAGE_TO_PERSIST","$JS.API.CONSUMER.INFO.SYNCWAVE_MESSAGE_TO_PERSIST.>","$JS.API.CONSUMER.MSG.NEXT.SYNCWAVE_MESSAGE_TO_PERSIST.>","$JS.ACK.SYNCWAVE_MESSAGE_TO_PERSIST.>"]'
    $natsRoles = @"
,
    { user: "message-seq", password: "$seqNats", permissions: { publish: $seqPublish, subscribe: ["_INBOX.>"] } },
    { user: "message-persist", password: "$persistNats", permissions: { publish: $persistPublish, subscribe: ["_INBOX.>"] } }
"@
  }
  if ($summaryDesktop) {
    $pushNats = Secret
    $pushRedis = Secret
    $redisRules += "user realtime-push on >$pushRedis ~syncwave:realtime:* ~syncwave:message:owner:* -@all +ping +get +mget +set +del +expire +pexpire +ttl +pttl +sadd +srem +smembers +eval +evalsha"
    $pushPublish = '["delivery.node.>","events.message.dlq.push.>","$JS.API.INFO","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_TO_PUSH","$JS.API.STREAM.INFO.SYNCWAVE_MESSAGE_DLQ","$JS.API.CONSUMER.INFO.SYNCWAVE_MESSAGE_TO_PUSH.>","$JS.API.CONSUMER.MSG.NEXT.SYNCWAVE_MESSAGE_TO_PUSH.>","$JS.ACK.SYNCWAVE_MESSAGE_TO_PUSH.>"]'
    $natsRoles += ",`n    { user: `"realtime-push`", password: `"$pushNats`", permissions: { publish: $pushPublish, subscribe: [`"_INBOX.>`"] } }"
  }
  if ($DesktopExecutable) {
    $realtimeRedis = Secret
    $outboxNats = Secret
    $gatewayNats = Secret
    $routerNats = Secret
    $redisRules += "user realtime on >$realtimeRedis ~syncwave:realtime:* -@all +ping +get +mget +set +del +expire +ttl +sadd +srem +smembers +eval"
    $outboxPublish = '["events.collaboration.>","events.files.file_reference.>","events.notification.fanout.>","$JS.API.INFO","$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS","$JS.API.STREAM.INFO.SYNCWAVE_FILES_REF_EVENTS","$JS.API.STREAM.INFO.SYNCWAVE_NOTIFICATION_FANOUT"]'
    $routerPublish = '["delivery.rtc.node.>","events.realtime.dlq.rtc","$JS.API.INFO","$JS.API.STREAM.INFO.SYNCWAVE_REALTIME_DLQ","$JS.API.STREAM.INFO.SYNCWAVE_COLLABORATION_EVENTS","$JS.API.CONSUMER.INFO.SYNCWAVE_COLLABORATION_EVENTS.rtc-call-delivery","$JS.API.CONSUMER.MSG.NEXT.SYNCWAVE_COLLABORATION_EVENTS.rtc-call-delivery","$JS.ACK.SYNCWAVE_COLLABORATION_EVENTS.rtc-call-delivery.>"]'
    $natsRoles += @"
,
    { user: "outbox", password: "$outboxNats", permissions: { publish: $outboxPublish, subscribe: ["_INBOX.>"] } },
    { user: "realtime", password: "$gatewayNats", permissions: { publish: ["presence.user.>"], subscribe: ["delivery.node.>","delivery.rtc.node.>","presence.user.>","_INBOX.>"] } },
    { user: "realtime-rtc", password: "$routerNats", permissions: { publish: $routerPublish, subscribe: ["_INBOX.>"] } }
"@
  }
  $redisRules | Set-Content -LiteralPath $redisAcl -Encoding ascii
  $redisArguments = @('--bind','127.0.0.1','--port',$redisPort,'--dir',$work,'--appendonly','no','--aclfile',$redisAcl)
  $redisProcess = Start-Process redis-server.exe -ArgumentList $redisArguments -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $evidence 'redis.log') -RedirectStandardError (Join-Path $evidence 'redis-errors.log')
  $services += $redisProcess
  Await-Port $redisPort $services[-1]
  @"
listen: 127.0.0.1:$natsPort
jetstream: { store_dir: "$((Join-Path $work 'js').Replace('\','/'))" }
authorization {
  users: [
    { user: "health", password: "$healthNats" },
    { user: "message-api", password: "$messageNats" }$natsRoles
  ]
}
"@ | Set-Content -LiteralPath $natsConfig
  $natsArguments = @('-c',$natsConfig)
  $natsProcess = Start-Process (Join-Path $native 'nats-server.exe') -ArgumentList $natsArguments -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $evidence 'nats.log') -RedirectStandardError (Join-Path $evidence 'nats-errors.log')
  $services += $natsProcess
  Await-Port $natsPort $services[-1]
  $env:PGPASSWORD = (Get-Content -LiteralPath (Join-Path $work 'pg.pass') -Raw).Trim()
  $provisionFile = Join-Path $work 'provision.sql'
  @"
CREATE ROLE syncwave_identity_runtime LOGIN PASSWORD '$identityRuntime' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_identity_migrator LOGIN PASSWORD '$identityMigrate' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_collaboration_runtime LOGIN PASSWORD '$collaborationRuntime' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE syncwave_collaboration_migrator LOGIN PASSWORD '$collaborationMigrate' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE DATABASE syncwave_identity OWNER syncwave_identity_migrator;
CREATE DATABASE syncwave_collaboration OWNER syncwave_collaboration_migrator;
REVOKE CONNECT ON DATABASE syncwave_identity FROM PUBLIC;
REVOKE CONNECT ON DATABASE syncwave_collaboration FROM PUBLIC;
GRANT CONNECT ON DATABASE syncwave_identity TO syncwave_identity_runtime;
GRANT CONNECT ON DATABASE syncwave_collaboration TO syncwave_collaboration_runtime;
\connect syncwave_identity
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_identity_runtime;
\connect syncwave_collaboration
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO syncwave_collaboration_runtime;
"@ | Set-Content -LiteralPath $provisionFile
  if ($ControlBudgetRounds) { 'CREATE EXTENSION pg_stat_statements;' | Add-Content -LiteralPath $provisionFile }
  if ($traceEnabled) {
    $sampleRate = if ($TakeoverSqlTrace -or $MediaCallbackSqlTrace) { '1' } else { '0.05' }
    $traceSettings = [ordered]@{
      'log_min_duration_statement' = '0'; 'log_parameter_max_length' = '0'; 'log_parameter_max_length_on_error' = '0'
      'auto_explain.log_min_duration' = '0'; 'auto_explain.sample_rate' = $sampleRate; 'auto_explain.log_format' = "'json'"
      'auto_explain.log_analyze' = 'on'; 'auto_explain.log_buffers' = 'on'; 'auto_explain.log_timing' = 'off'
      'auto_explain.log_parameter_max_length' = '0'
    }
    foreach ($setting in $traceSettings.GetEnumerator()) {
      "ALTER ROLE syncwave_collaboration_runtime IN DATABASE syncwave_collaboration SET $($setting.Key) TO $($setting.Value);" |
        Add-Content -LiteralPath $provisionFile
    }
    "sql_trace=duration for every statement, auto_explain_sample_rate=$sampleRate" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
  }
  Invoke-Check 'psql.exe' @('-X','-h','127.0.0.1','-p',$pgPort,'-U','fixture_admin','-d','postgres','-v','ON_ERROR_STOP=1','-f',$provisionFile) 'provision.log'
  Remove-Item Env:\PGPASSWORD
  $env:SYNCWAVE_P0_IDENTITY_POSTGRES_URL = "postgresql://syncwave_identity_runtime:$($identityRuntime)@127.0.0.1:$pgPort/syncwave_identity"
  $env:SYNCWAVE_POSTGRES_URL = "postgresql://syncwave_collaboration_runtime:$($collaborationRuntime)@127.0.0.1:$pgPort/syncwave_collaboration"
  $env:SYNCWAVE_IDENTITY_MIGRATE_POSTGRES_URL = "postgresql://syncwave_identity_migrator:$($identityMigrate)@127.0.0.1:$pgPort/syncwave_identity"
  $env:SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL = "postgresql://syncwave_collaboration_migrator:$($collaborationMigrate)@127.0.0.1:$pgPort/syncwave_collaboration"
  $env:SYNCWAVE_REDIS_URL = "redis://health:$($healthRedis)@127.0.0.1:$redisPort/0"
  $env:SYNCWAVE_BUSINESS_REDIS_URL = "redis://identity:$($identityRedis)@127.0.0.1:$redisPort/0"
  $env:SYNCWAVE_MESSAGE_REDIS_URL = "redis://collaboration:$($collaborationRedis)@127.0.0.1:$redisPort"
  $env:SYNCWAVE_NATS_URL = "nats://127.0.0.1:$natsPort"
  $env:SYNCWAVE_NATS_USER = 'health'
  $env:SYNCWAVE_NATS_PASSWORD = $healthNats
  $env:SYNCWAVE_MESSAGE_NATS_USER = 'message-api'
  $env:SYNCWAVE_MESSAGE_NATS_PASSWORD = $messageNats
  $env:SYNCWAVE_REALTIME_INTERNAL_URL = 'http://127.0.0.1:1'
  $env:SYNCWAVE_FILES_INTERNAL_URL = 'http://127.0.0.1:1'
  $names = @('REALTIME_SERVICE_TOKEN','IDENTITY_SERVICE_COLLABORATION_TOKEN','IDENTITY_SERVICE_REALTIME_TOKEN',
    'IDENTITY_SERVICE_FILES_TOKEN','IDENTITY_SERVICE_SOCIAL_TOKEN','IDENTITY_SERVICE_NOTIFICATIONS_TOKEN',
    'COLLABORATION_SERVICE_REALTIME_TOKEN','COLLABORATION_SERVICE_FILES_TOKEN','COLLABORATION_SERVICE_SOCIAL_TOKEN',
    'COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN','SYNC_TOKEN_SECRET','FILES_SERVICE_TOKEN','FILES_READ_GRANT_SECRET',
    'P0_NODE_A_TOKEN','P0_NODE_B_TOKEN','RTC_LIVEKIT_API_SECRET','RTC_LIVEKIT_API_KEY')
  foreach ($name in $names) { [Environment]::SetEnvironmentVariable("SYNCWAVE_$name", (Secret), 'Process') }
  $env:SYNCWAVE_IDENTITY_SERVICE_TOKEN = $env:SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN
  $env:SYNCWAVE_RTC_P1_CALL_COMMANDS = 'true'
  if ($MediaExpiryBoundary) {
    $env:SYNCWAVE_RTC_MEDIA_EXPIRY_BOUNDARY = 'true'
    'rtc_media_expiry_boundary=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    foreach ($source in 'services/collaboration/src/rtc.rs','services/collaboration/src/http.rs') {
      "$source sha256=$((Get-FileHash -LiteralPath $source).Hash)" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
  }
  $env:SYNCWAVE_RTC_P1_CALL_READS = 'true'
  $env:SYNCWAVE_RTC_P1_GROUP_CONTROLS = 'true'
  if ($summaryPipeline) {
    if ($SummaryDelivery) {
      $env:SYNCWAVE_RTC_FIXTURE_SUMMARY_DELIVERY = 'true'
      $env:SYNCWAVE_RTC_FIXTURE_SUMMARY_FAULT = $SummaryFault
      $env:SYNCWAVE_MESSAGE_CLAIM_LEASE_MS = '500'
      "summary_fault=$SummaryFault" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($ControlBudgetSummary) { $env:SYNCWAVE_RTC_CONTROL_BUDGET_SUMMARY = 'true' }
    $env:SYNCWAVE_MESSAGE_SHARDS = '1'
    $env:SYNCWAVE_MESSAGE_SEQ_NATS_USER = 'message-seq'
    $env:SYNCWAVE_MESSAGE_SEQ_NATS_PASSWORD = $seqNats
    $env:SYNCWAVE_MESSAGE_PERSIST_NATS_USER = 'message-persist'
    $env:SYNCWAVE_MESSAGE_PERSIST_NATS_PASSWORD = $persistNats
    foreach ($source in @('services/collaboration/src/rtc_call_summary.rs', 'services/collaboration/src/message_accept.rs',
        'services/collaboration/src/content.rs', 'services/collaboration/migrations/0025_rtc_call_summary_delivery.sql',
        'services/collaboration/tests/rtc_fixture/summary_delivery.rs', $PSCommandPath)) {
      "$(Split-Path -Leaf $source) sha256=$((Get-FileHash -LiteralPath $source).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
  }
  if ($ControlBudgetRounds) {
    $env:SYNCWAVE_RTC_CONTROL_BUDGET_ROUNDS = [string]$ControlBudgetRounds
    $env:SYNCWAVE_RTC_CONTROL_BUDGET_OUTPUT = Join-Path $evidence 'control-budget.jsonl'
    $env:SYNCWAVE_RTC_CONTROL_BUDGET_GROUP = $ControlBudgetGroup.ToString().ToLowerInvariant()
    $env:SYNCWAVE_RTC_CONTROL_BUDGET_SPARSE = $ControlBudgetSparseHistory.ToString().ToLowerInvariant()
    if ($ControlBudgetBackupRestore) { $env:SYNCWAVE_RTC_BACKUP_HISTORY_WITNESS = Join-Path $work 'backup-history.json' }
    @("control_budget_rounds_per_grade=$ControlBudgetRounds", "control_budget_group=$ControlBudgetGroup",
      "control_budget_summary=$ControlBudgetSummary",
      "control_budget_sparse_history=$ControlBudgetSparseHistory") |
      Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
  }
  if ($SignalRecoveryChromium) {
    $env:SYNCWAVE_RTC_P1_CALL_COMMANDS = 'false'
    $env:SYNCWAVE_RTC_P0_CANDIDATE = $ProtectedLiveKit
    $env:SYNCWAVE_RTC_P0_MEDIA_FAULT = 'sdk-signal-recovery'
    $env:SYNCWAVE_RTC_R0_NODE = (Get-Command node.exe -CommandType Application | Select-Object -First 1).Source
    $env:SYNCWAVE_RTC_R0_CHROMIUM = $SignalRecoveryChromium
    $env:SYNCWAVE_RTC_R0_LEGACY_SIGNAL = $LegacySignaling.ToString().ToLowerInvariant()
    $env:SYNCWAVE_RTC_R0_BROWSER_PROBE = (Resolve-Path -LiteralPath '../syncwave-web/tests/rtc-p0/stock-signaling-browser.mjs').Path
    "sdk_legacy_signaling=$LegacySignaling" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    foreach ($source in @($ProtectedLiveKit, $SignalRecoveryChromium, $env:SYNCWAVE_RTC_R0_BROWSER_PROBE,
        'services/collaboration/tests/rtc_fixture/signal_recovery.rs', $PSCommandPath, '../syncwave-web/pnpm-lock.yaml')) {
      "$(Split-Path -Leaf $source) sha256=$((Get-FileHash -LiteralPath $source).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
  }
  if ($RustSfuBinary) {
    $env:SYNCWAVE_RTC_P1_CALL_COMMANDS = 'false'
    $env:SYNCWAVE_RTC_P0_CANDIDATE = $ProtectedLiveKit
    $env:SYNCWAVE_RTC_P0_MEDIA_FAULT = 'rust-sfu-preflight'
    $env:SYNCWAVE_RTC_R1_SFU_BINARY = $RustSfuBinary
    $env:SYNCWAVE_RTC_R1_PACING_TRACE = $RustSfuPacingTrace.ToString().ToLowerInvariant()
    $env:SYNCWAVE_RTC_R1_NODE = (Get-Command node.exe -CommandType Application -All |
      Where-Object Version -eq '24.24.0.0' | Select-Object -First 1).Source
    if (!$env:SYNCWAVE_RTC_R1_NODE) { throw 'The locked R1 SDK fixture needs Node 24.24.0' }
    $env:SYNCWAVE_RTC_R1_PREFLIGHT_PROBE = (Resolve-Path -LiteralPath '../syncwave-web/tests/rtc-p0/rust-sfu-preflight.mjs').Path
    if ($RustSdkChromium) {
      $env:SYNCWAVE_RTC_R1_CHROMIUM = (Resolve-Path -LiteralPath $RustSdkChromium).Path
      "chromium_sha256=$((Get-FileHash -LiteralPath $env:SYNCWAVE_RTC_R1_CHROMIUM).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($RustSfuWssCertificate) {
      $env:SYNCWAVE_RTC_R1_WSS_CERT_DIR = (Resolve-Path -LiteralPath $RustSfuWssCertificate).Path
      $env:SYNCWAVE_RTC_R1_WSS_PROBE = (Resolve-Path -LiteralPath '../syncwave-web/tests/rtc-p0/rust-sfu-v1-join.mjs').Path
      $env:SYNCWAVE_RTC_R1_WSS_OPUS = $RustSfuOpus.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_DATA_POLICY = $RustSfuDataPolicy.ToString().ToLowerInvariant()
      if ($RustSfuDataPolicy) {
        'r1_data_policy=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_WSS_VP8 = $RustSfuVp8.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_WSS_SIMULCAST = $RustSfuSimulcast.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_WSS_ADAPTIVE = $RustSfuAdaptive.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_ADAPTIVE_GO_REFERENCE = $GoSfuAdaptiveReference.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_GO_PARTITION_FIRST = $GoSfuPartitionFirst.ToString().ToLowerInvariant()
      if ($GoSfuPartitionFirst) {
        'r1_go_partition_first=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_GO_SEND_SIDE_BWE = $GoSfuSendSideBwe.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_WSS_SHARE = $RustSfuScreenShare.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_WSS_SHARE_COEXIST = $RustSfuShareCoexist.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_WSS_SHARE_PRIORITY = $RustSfuSharePriority.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_ISOLATE_SHARE_PUBLISHER = $RustSfuIsolateSharePublisher.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_SHARE_ENCODER_PROBE_KBPS = if ($RustSfuShareEncoderProbeKbps) { [string]$RustSfuShareEncoderProbeKbps } else { $null }
      $env:SYNCWAVE_RTC_R1_CAMERA_LOW_PROBE_KBPS = if ($RustSfuCameraLowProbeKbps) { [string]$RustSfuCameraLowProbeKbps } else { $null }
      $env:SYNCWAVE_RTC_R1_CAMERA_LOW_6FPS = $RustSfuCameraLow6fps.ToString().ToLowerInvariant()
      if ($RustSfuCameraLowProbeKbps) {
        @("r1_camera_low_probe_kbps=$RustSfuCameraLowProbeKbps", "r1_camera_low_probe_fps=$(if ($RustSfuCameraLow6fps) { 6 } else { 12 })") |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_SHARE_MOTION_PROBE = $RustSfuShareMotionProbe.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_SHARE_SPEECH_PROBE = $RustSfuShareSpeechProbe.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_SHARE_OPUS_40MS = $RustSfuShareOpus40ms.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_SHARE_SCALABILITY_PROBE = if ($RustSfuShareScalabilityProbe) { $RustSfuShareScalabilityProbe } else { $null }
      if ($RustSfuShareOpus40ms) {
        'r1_share_opus_packet_time_ms=40' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuShareSpeechProbe) {
        'r1_share_speech_probe=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuShareScalabilityProbe) {
        "r1_share_scalability_probe=$RustSfuShareScalabilityProbe" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuShareMotionProbe) {
        'r1_share_motion_probe=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuShareEncoderProbeKbps) {
        "r1_share_encoder_diagnostic_kbps=$RustSfuShareEncoderProbeKbps" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_WSS_H264 = $RustSfuH264.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_H264_SPS = $RustSfuH264Sps.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_H264_ASYMMETRIC_HIGH = $RustSfuH264AsymmetricHigh.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_H264_MAIN_SOURCE = $RustSfuH264MainSource.ToString().ToLowerInvariant()
      if ($RustSfuPionHighPublisher) {
        $env:SYNCWAVE_RTC_R1_PION_HIGH_PUBLISHER = (Resolve-Path -LiteralPath $RustSfuPionHighPublisher).Path
        $env:SYNCWAVE_RTC_R1_PION_HIGH_PROFILE = if ($RustSfuPionHighControl) { '64001f' } else { '640033' }
        "h264_pion_publisher_sha256=$((Get-FileHash -LiteralPath $env:SYNCWAVE_RTC_R1_PION_HIGH_PUBLISHER).Hash)" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        "h264_pion_offer_profile=$env:SYNCWAVE_RTC_R1_PION_HIGH_PROFILE" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuH264AsymmetricHigh) { 'h264_asymmetric_high=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt') }
      if ($RustSfuH264MainSource) { 'h264_main_webcodecs_source=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt') }
      if ($RustSfuH264Sps) {
        "h264_receiver_sps=true parser_sha256=$((Get-FileHash -LiteralPath '../syncwave-web/tests/rtc-p0/h264-sps.mjs').Hash)" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_RTX = $RustSfuRtx.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_RTX_RETRY = $RustSfuRtxRetry.ToString().ToLowerInvariant()
      if ($RustSfuRtx) {
        "r1_rtx=true drop_first_repair=$RustSfuRtxRetry proxy_sha256=$((Get-FileHash -LiteralPath '../syncwave-web/tests/rtc-p0/direct-rtx-proxy.mjs').Hash)" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuTurn) {
        $binary = Join-Path $work 'rtc-r1-turn.exe'
        $turnSourceEvidence = ''
        if ($RustSfuTurnArtifact) {
          Copy-Item -LiteralPath $RustSfuTurnArtifact -Destination $binary
          if ((Get-FileHash -LiteralPath $binary).Hash -ne $RustSfuTurnArtifactSha256) {
            throw 'Copied R1 TURN artifact does not match the recorded SHA-256'
          }
          'turn_artifact=pinned_binary' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        } else {
          $upstream = (Resolve-Path -LiteralPath '../research/repos/livekit').Path
          $source = (Resolve-Path -LiteralPath 'tests/fixture/rtc-r0/browser_peer_turn.go').Path
          $env:GOTOOLCHAIN = 'go1.27.4'
          $env:GOPROXY = 'off'
          Invoke-Check 'go.exe' @('-C',$upstream,'build','-trimpath','-mod=readonly','-o',$binary,$source) 'r1-turn-build.log'
          $turnSourceEvidence = " turn_fixture_sha256=$((Get-FileHash -LiteralPath $source).Hash)"
        }
        $env:SYNCWAVE_RTC_R1_TURN_PROBE = $binary
        $env:SYNCWAVE_RTC_R1_TURN_TRANSPORT = $RustSfuTurn
        $env:SYNCWAVE_RTC_R1_ISSUED_TURN_PORT = if ($RustSfuIssuedTurn) { [string](Free-Port) } else { $null }
        $env:SYNCWAVE_RTC_R1_ISSUED_TURN_SECRET = if ($RustSfuIssuedTurn) { Secret } else { $null }
        if ($RustSfuIssuedTurn) { 'r1_issued_turn=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt') }
        $env:SYNCWAVE_RTC_R1_WEAK_TURN_SEED = if ($RustSfuWeakTurnSeed) { [string]$RustSfuWeakTurnSeed } else { $null }
        "r1_turn=$RustSfuTurn pion_turn_sha256=$((Get-FileHash -LiteralPath $binary).Hash)$turnSourceEvidence" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        if ($RustSfuWeakTurnSeed) {
          "r1_weak_turn_seed=$RustSfuWeakTurnSeed weak_turn_link_sha256=$((Get-FileHash -LiteralPath '../syncwave-web/tests/rtc-p0/weak-turn-link.mjs').Hash)" |
            Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
        $env:SYNCWAVE_RTC_R1_TWCC = $RustSfuTwcc.ToString().ToLowerInvariant()
        $env:SYNCWAVE_RTC_R1_RTCP_REPORTS = $RustSfuRtcpReports.ToString().ToLowerInvariant()
        if ($RustSfuTwcc -or $RustSfuRtcpReports) {
          "r1_twcc=$RustSfuTwcc r1_rtcp_reports=$RustSfuRtcpReports turn_feedback_observer_sha256=$((Get-FileHash -LiteralPath '../syncwave-web/tests/rtc-p0/turn-feedback-observer.mjs').Hash)" |
            Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
      } else {
        $env:SYNCWAVE_RTC_R1_TURN_PROBE = $null
        $env:SYNCWAVE_RTC_R1_TURN_TRANSPORT = $null
        $env:SYNCWAVE_RTC_R1_ISSUED_TURN_PORT = $null
        $env:SYNCWAVE_RTC_R1_ISSUED_TURN_SECRET = $null
        $env:SYNCWAVE_RTC_R1_WEAK_TURN_SEED = $null
        $env:SYNCWAVE_RTC_R1_TWCC = $null
        $env:SYNCWAVE_RTC_R1_RTCP_REPORTS = $null
      }
      if ($RustSfuH264) {
        $env:SYNCWAVE_RTC_R1_H264_FORMAT = $RustSfuH264Format
        "r1_h264_format=$RustSfuH264Format" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_WSS_RESUME = $RustSfuResume.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_ICE_RESTART = $RustSfuIceRestart.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_R1_FULL_RECONNECT = $RustSfuFullReconnect.ToString().ToLowerInvariant()
      if ($RustSfuIceRestart) { 'r1_ice_restart=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt') }
      if ($RustSfuFullReconnect) { 'r1_full_reconnect=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt') }
      $env:SYNCWAVE_RTC_R1_NODE_CAPACITY = $RustSfuNodeCapacity.ToString().ToLowerInvariant()
      if ($RustSfuNodeCapacity) {
        "r1_node_max_sessions=2" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      $env:SYNCWAVE_RTC_R1_WSS_REFRESH = $RustSfuRefresh.ToString().ToLowerInvariant()
      "r1_v1_opus=$RustSfuOpus r1_v1_vp8=$RustSfuVp8 r1_v1_screen_share=$RustSfuScreenShare r1_v1_h264=$RustSfuH264 r1_v1_resume=$RustSfuResume r1_v1_refresh=$RustSfuRefresh" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      if ($RustSfuSimulcast) {
        "r1_v1_simulcast=true" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuShareCoexist) {
        "r1_v1_share_coexist=true share_priority=$RustSfuSharePriority" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustSfuAdaptive -or $RustSfuNodeCapacity -or $RustRoomServiceRemove) {
        $env:SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET = Secret
        $env:SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET = Secret
      }
      if ($RustSfuAdaptive) {
        "r1_v1_adaptive=true go_reference=$GoSfuAdaptiveReference go_send_side_bwe=$GoSfuSendSideBwe isolate_share_publisher=$RustSfuIsolateSharePublisher" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      foreach ($source in @($env:SYNCWAVE_RTC_R1_WSS_PROBE, (Join-Path $env:SYNCWAVE_RTC_R1_WSS_CERT_DIR 'root.cer'))) {
        "$(Split-Path -Leaf $source) sha256=$((Get-FileHash -LiteralPath $source).Hash)" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
    }
    if ($RustRoomServiceProbe) {
      $env:SYNCWAVE_RTC_R1_ROOM_SERVICE_PROBE = (Resolve-Path -LiteralPath $RustRoomServiceProbe).Path
      $env:SYNCWAVE_RTC_R1_ROOM_SERVICE_MUTE = $RustRoomServiceMute
      $env:SYNCWAVE_RTC_R1_ROOM_SERVICE_SUBSCRIPTIONS = $RustRoomServiceSubscriptions
      $env:SYNCWAVE_RTC_R1_ROOM_SERVICE_METADATA = $RustRoomServiceMetadata
      $env:SYNCWAVE_RTC_R1_ROOM_SERVICE_REMOVE = $RustRoomServiceRemove
      $env:SYNCWAVE_RTC_R1_ROOM_SERVICE_PARTICIPANT_UPDATE = $RustRoomServiceParticipantUpdate
      if ($RustRoomServiceParticipantUpdate) {
        "r1_room_service_participant_update=$RustRoomServiceParticipantUpdate" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustRoomServiceRemove) {
        "r1_room_service_remove=$RustRoomServiceRemove" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustRoomServiceMetadata) {
        "r1_room_service_metadata=$RustRoomServiceMetadata" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustRoomServiceSubscriptions) {
        "r1_room_service_subscriptions=$RustRoomServiceSubscriptions" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      if ($RustRoomServiceMute) {
        "r1_room_service_mute=$RustRoomServiceMute" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
      foreach ($source in @($env:SYNCWAVE_RTC_R1_ROOM_SERVICE_PROBE, 'tests/fixture/rtc-r0/roomservice_reference_test.go', 'media/sfu/src/rooms/management.rs')) {
        "$(Split-Path -Leaf $source) sha256=$((Get-FileHash -LiteralPath $source).Hash)" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
    }
    foreach ($source in @($RustSfuBinary, $ProtectedLiveKit, $env:SYNCWAVE_RTC_R1_PREFLIGHT_PROBE,
        'services/collaboration/tests/rtc_fixture/rust_sfu_preflight.rs', 'media/sfu/protocol/livekit.pb', $PSCommandPath)) {
      "$(Split-Path -Leaf $source) sha256=$((Get-FileHash -LiteralPath $source).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
  }
  if ($CandidateDriver) {
    $env:SYNCWAVE_RTC_P1_CALL_COMMANDS = $MediaCallbackSqlTrace.ToString().ToLowerInvariant()
    $env:SYNCWAVE_RTC_P0_CANDIDATE = $ProtectedLiveKit
    $env:SYNCWAVE_RTC_P0_CANDIDATE_DRIVER = $CandidateDriver
    $env:SYNCWAVE_RTC_P0_MEDIA_FAULT = if ($MediaPartition) { 'partition' } elseif ($MediaNodeExit) { 'media-node-exit' } else { 'healthy' }
    if ($AuthorityMediaPause) {
      $env:SYNCWAVE_RTC_P0_MEDIA_FAULT = 'media-node-pause'
      if ($PausedAuthorityPartition) { $env:SYNCWAVE_RTC_FIXTURE_PAUSED_AUTHORITY_PARTITION = 'true' }
      "paused_authority_partition=$PausedAuthorityPartition" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($ConcurrentMediaTakeover) { $env:SYNCWAVE_RTC_FIXTURE_CONCURRENT_TAKEOVER = 'true' }
    if ($StandbyDrained) { $env:SYNCWAVE_RTC_FIXTURE_STANDBY_DRAINED = 'true' }
    if ($AuthorityIdentityRestart) {
      $env:SYNCWAVE_RTC_P0_MEDIA_FAULT = 'identity-restart'
      if ($RevokeBeforeIdentityRecovery) { $env:SYNCWAVE_RTC_FIXTURE_REVOKE_BEFORE_MEDIA = 'true' }
    }
    if ($AuthorityIdentityRestart -or $MediaIdentityProcessThreads) {
      $env:SYNCWAVE_RTC_IDENTITY_FIXTURE_HEALTH_REDIS = $env:SYNCWAVE_REDIS_URL
      $env:SYNCWAVE_RTC_IDENTITY_FIXTURE_BUSINESS_REDIS = $env:SYNCWAVE_BUSINESS_REDIS_URL
      $identityProfile = if ($MediaIdentityProcessThreads) { 'release' } else { 'debug' }
      $env:SYNCWAVE_RTC_IDENTITY_FIXTURE_BINARY = Join-Path $env:CARGO_TARGET_DIR "$identityProfile/identity-server.exe"
    }
    if ($AuthorityPostgresRestart) {
      $env:SYNCWAVE_RTC_P0_MEDIA_FAULT = 'postgres-restart'
      $env:SYNCWAVE_RTC_P0_POSTGRES_FIXTURE_DATA = $pgData
      $env:SYNCWAVE_RTC_P0_POSTGRES_FIXTURE_PORT = [string]$pgPort
      $env:SYNCWAVE_RTC_P0_POSTGRES_FAULT_EVIDENCE = $evidence
    }
    @("media_fault=$env:SYNCWAVE_RTC_P0_MEDIA_FAULT", "livekit_sha256=$((Get-FileHash -LiteralPath $ProtectedLiveKit).Hash)",
      "driver_sha256=$((Get-FileHash -LiteralPath $CandidateDriver).Hash)") | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    if ($MediaCallbackSqlTrace) {
      $env:SYNCWAVE_RTC_P1_MEDIA_CALLBACKS = 'true'
      $env:SYNCWAVE_RTC_FIXTURE_CALLBACK_HISTORY = 'true'
      $env:SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET = Secret
      $env:SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET = Secret
      foreach ($source in 'services/collaboration/src/rtc_commands.rs','services/collaboration/src/rtc_media_events.rs',
          'services/collaboration/migrations/0017_rtc_media_events.sql',$PSCommandPath) {
        "$(Split-Path -Leaf $source) sha256=$((Get-FileHash -LiteralPath $source).Hash)" |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
    }
    if ($MediaLoadSources) {
      $env:SYNCWAVE_RTC_P1_PUBLISH_QUOTA = 'true'
      $env:SYNCWAVE_RTC_MEDIA_LOAD_SOURCES = $MediaLoadSources
      "source_manifest_sha256=$((Get-FileHash -LiteralPath (Join-Path $MediaLoadSources 'manifest.json')).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      if ($MediaLoadRooms) {
        $env:SYNCWAVE_RTC_MEDIA_LOAD_ROOMS = [string]$MediaLoadRooms
        $env:SYNCWAVE_RTC_MEDIA_LOAD_PROFILE = $MediaLoadProfile
        $env:SYNCWAVE_RTC_MEDIA_LOAD_SECONDS = [string]$MediaLoadSeconds
        $env:SYNCWAVE_RTC_MEDIA_ROOM_SOURCE_CLOCK = $MediaRoomSourceClock.ToString().ToLowerInvariant()
        $env:SYNCWAVE_RTC_MEDIA_SOURCE_CLOCK_SEATS = [string]$MediaSourceClockSeats
        if ($MediaControlThreads) {
          $env:SYNCWAVE_RTC_MEDIA_CONTROL_THREADS = [string]$MediaControlThreads
        }
        $env:SYNCWAVE_RTC_MEDIA_SOAK_SAMPLE_SECONDS = if ($MediaSoakSampleSeconds) { [string]$MediaSoakSampleSeconds } else { $null }
        $env:SYNCWAVE_RTC_MEDIA_SOAK_EVIDENCE = if ($MediaSoakSampleSeconds) { $evidence } else { $null }
        $env:SYNCWAVE_RTC_SOAK_RETIRE_ROOM = if ($soakRetirementRequested) { [string]$MediaSoakRetireRoom } else { $null }
        $env:SYNCWAVE_RTC_SOAK_RETIRE_AFTER_WINDOWS = if ($soakRetirementRequested) { [string]$MediaSoakRetireAfterWindows } else { $null }
        $env:SYNCWAVE_RTC_SOAK_REPLACE_ROOM = if ($MediaSoakReplaceRoom) { 'true' } else { $null }
        if ($MediaSoakSampleSeconds) {
          "media_soak_sample_seconds=$MediaSoakSampleSeconds" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
        if ($soakRetirementRequested) {
          @("media_soak_retire_room=$MediaSoakRetireRoom", "media_soak_retire_after_windows=$MediaSoakRetireAfterWindows") |
            Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
        if ($MediaSoakReplaceRoom) {
          'media_soak_replace_room=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
        if ($MediaChurnRounds) {
          $env:SYNCWAVE_RTC_MEDIA_LOAD_MIX = if ($MediaLoadMix) { $MediaLoadMix } else { $null }
          $env:SYNCWAVE_RTC_MEDIA_CHURN_ROUNDS = [string]$MediaChurnRounds
          $env:SYNCWAVE_RTC_MEDIA_JOIN_RAMP_MS = [string]$MediaJoinRampMs
          $env:SYNCWAVE_RTC_MEDIA_PREPARE_BATCH_DELAY_MS = [string]$MediaPrepareBatchDelayMs
          $env:SYNCWAVE_RTC_MEDIA_DEFER_PUBLISH = $MediaDeferPublish.ToString().ToLowerInvariant()
          $env:SYNCWAVE_RTC_MEDIA_GRACEFUL_LEAVE = $MediaGracefulLeave.ToString().ToLowerInvariant()
          $env:SYNCWAVE_RTC_MEDIA_PUBLISH_SPREAD_MS = [string]$MediaPublishSpreadMs
          $env:SYNCWAVE_RTC_MEDIA_SPREAD_ROOM_PUBLISH = $MediaSpreadRoomPublish.ToString().ToLowerInvariant()
          $env:SYNCWAVE_RTC_MEDIA_SEAT_JOIN_PARALLEL = [string]$MediaSeatJoinParallel
          $env:SYNCWAVE_RTC_MEDIA_SEAT_PUBLISH_PARALLEL = [string]$MediaSeatPublishParallel
          $env:SYNCWAVE_RTC_P1_MEDIA_CALLBACKS = 'true'
          $env:SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET = Secret
          $env:SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET = Secret
        }
        $env:SYNCWAVE_RTC_MEDIA_LOAD_UDP_SOCKETS = [string]$MediaUdpSockets
        $env:SYNCWAVE_RTC_MEDIA_LOAD_ICE_PORTS = if ($MediaIcePortsPerNode) { [string]$MediaIcePortsPerNode } else { $null }
        $env:SYNCWAVE_RTC_MEDIA_FIXED_OPUS_RTP = if ($MediaFixedOpusRtp) { 'true' } else { $null }
        $env:SYNCWAVE_RTC_MEDIA_STAGGER_VOICE_CLOCKS = if ($MediaStaggerVoiceClocks) { 'true' } else { $null }
        $env:SYNCWAVE_RTC_MEDIA_BALANCE_NODE_PROFILES = if ($MediaBalanceNodeProfiles) { 'true' } else { $null }
        $env:SYNCWAVE_RTC_MEDIA_LOAD_WORKERS = [string]$MediaLoadWorkers
        if ($MediaLoadSshTarget) {
          $env:SYNCWAVE_RTC_MEDIA_LOAD_SSH_EXE = $mediaSsh
          $env:SYNCWAVE_RTC_MEDIA_LOAD_SSH_TARGET = $MediaLoadSshTarget
          $env:SYNCWAVE_RTC_MEDIA_LOAD_KNOWN_HOSTS = $MediaLoadKnownHosts
          $env:SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_DRIVER = $MediaLoadRemoteDriver
          $env:SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_SOURCES = $MediaLoadRemoteSources
          $env:SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_LAUNCHER = $MediaLoadRemoteLauncher
          $env:SYNCWAVE_RTC_MEDIA_LOAD_LAUNCHER_SHA256 = (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'run-capacity-worker-windows.ps1')).Hash
          $env:SYNCWAVE_RTC_MEDIA_LOAD_REMOTE_FIRST_PORT = [string]$MediaLoadRemoteFirstPort
          $env:SYNCWAVE_RTC_MEDIA_LOAD_NODE_IP = $MediaLoadNodeIPv4
          $env:SYNCWAVE_RTC_MEDIA_LOAD_DRIVER_SHA256 = (Get-FileHash -LiteralPath $CandidateDriver).Hash
          $env:SYNCWAVE_RTC_MEDIA_LOAD_MANIFEST_SHA256 = (Get-FileHash -LiteralPath (Join-Path $MediaLoadSources 'manifest.json')).Hash
          $env:SYNCWAVE_RTC_MEDIA_LOAD_CONTROLLER_ID = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData(
            [Text.Encoding]::UTF8.GetBytes([Environment]::MachineName.ToUpperInvariant())
          ))
          @("media_node_ipv4=$MediaLoadNodeIPv4", "media_load_remote_first_port=$MediaLoadRemoteFirstPort",
            "media_load_controller_id=$env:SYNCWAVE_RTC_MEDIA_LOAD_CONTROLLER_ID",
            "media_load_known_hosts_sha256=$((Get-FileHash -LiteralPath $MediaLoadKnownHosts).Hash)",
            "media_load_remote_launcher_sha256=$env:SYNCWAVE_RTC_MEDIA_LOAD_LAUNCHER_SHA256") |
            Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        } else {
          Remove-Item Env:\SYNCWAVE_RTC_MEDIA_LOAD_SSH_TARGET -ErrorAction SilentlyContinue
        }
        if ($MediaNodeGoProcs) { $env:SYNCWAVE_RTC_MEDIA_NODE_GO_PROCS = [string]$MediaNodeGoProcs }
        if ($MediaWorkerGoProcs) { $env:SYNCWAVE_RTC_MEDIA_WORKER_GO_PROCS = [string]$MediaWorkerGoProcs }
        if ($MediaNodeCpuMasks) {
          $env:SYNCWAVE_RTC_MEDIA_NODE_CPU_MASKS = $MediaNodeCpuMasks
          $env:SYNCWAVE_RTC_MEDIA_WORKER_CPU_MASKS = $MediaWorkerCpuMasks
          $env:SYNCWAVE_RTC_MEDIA_NODE_CPU_POOL_SHARED = $MediaShareNodeCpuPool.ToString().ToLowerInvariant()
          $env:SYNCWAVE_RTC_MEDIA_WORKER_CPU_POOL_SHARED = $MediaShareWorkerCpuPool.ToString().ToLowerInvariant()
          @("media_node_cpu_masks=$MediaNodeCpuMasks", "media_worker_cpu_masks=$MediaWorkerCpuMasks",
            "media_node_cpu_pool_shared=$MediaShareNodeCpuPool", "media_worker_cpu_pool_shared=$MediaShareWorkerCpuPool") |
            Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
          "media_cpu_affinity.rs sha256=$((Get-FileHash -LiteralPath 'services/collaboration/tests/rtc_fixture/media_cpu_affinity.rs').Hash)" |
            Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        } else {
          $env:SYNCWAVE_RTC_MEDIA_NODE_CPU_MASKS = $null
          $env:SYNCWAVE_RTC_MEDIA_WORKER_CPU_MASKS = $null
          $env:SYNCWAVE_RTC_MEDIA_NODE_CPU_POOL_SHARED = $null
          $env:SYNCWAVE_RTC_MEDIA_WORKER_CPU_POOL_SHARED = $null
        }
        $env:SYNCWAVE_RTC_MEDIA_CONTROL_CPU_MASK = if ($MediaControlCpuMask) { $MediaControlCpuMask } else { $null }
        if ($MediaControlCpuMask) {
          "media_control_cpu_mask=$MediaControlCpuMask" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
        $resourceTargets = Join-Path $work 'media-resource-targets.json'
        $resourceStop = Join-Path $work 'media-resource-stop'
        $env:SYNCWAVE_RTC_MEDIA_LOAD_RESOURCE_TARGETS = $resourceTargets
        $env:SYNCWAVE_RTC_MEDIA_LOAD_NODE_METRICS = Join-Path $evidence 'media-node-metrics.jsonl'
        if ($MediaCapacityProfile) {
          $profileDirectory = Join-Path $evidence 'profile'
          if (Test-Path -LiteralPath (Join-Path $profileDirectory 'begin-profile')) { throw 'Use a new evidence path for the capacity profile' }
          New-Item -ItemType Directory -Path $profileDirectory -Force | Out-Null
          $env:SYNCWAVE_RTC_FIXTURE_PROFILE_DIRECTORY = $profileDirectory
        }
        $resourceJob = Start-Job -ArgumentList $resourceTargets,$resourceStop,(Join-Path $evidence 'media-resources.jsonl') -ScriptBlock {
          param($targetsFile, $stopFile, $durationLog)
          while (!(Test-Path -LiteralPath "$targetsFile.1.1") -and !(Test-Path -LiteralPath $stopFile)) { Start-Sleep -Milliseconds 100 }
          if (!(Test-Path -LiteralPath "$targetsFile.1.1")) { return }
          $cycle = 0
          $batch = 0
          $writer = [IO.StreamWriter]::new($durationLog)
          try {
            while (!(Test-Path -LiteralPath $stopFile)) {
              while (Test-Path -LiteralPath "$targetsFile.$($cycle+1).1") {
                $cycle++
                $batch = 0
              }
              while (Test-Path -LiteralPath "$targetsFile.$cycle.$($batch+1)") {
                $batch++
                $targets = Get-Content -Raw -LiteralPath "$targetsFile.$cycle.$batch" | ConvertFrom-Json -AsHashtable
              }
              $timestamp = [DateTimeOffset]::UtcNow.ToString('o')
              foreach ($target in $targets.GetEnumerator()) {
                $process = Get-Process -Id $target.Value -ErrorAction SilentlyContinue
                if ($process) {
                  $writer.WriteLine((@{utc=$timestamp;cycle=$cycle;role=$target.Key;pid=$target.Value;cpu_seconds=$process.CPU;
                    rss_bytes=$process.WorkingSet64;private_bytes=$process.PrivateMemorySize64;handles=$process.HandleCount} | ConvertTo-Json -Compress))
                }
              }
              $writer.Flush()
              Start-Sleep -Milliseconds 250
            }
          } finally { $writer.Dispose() }
        }
        @("media_load_rooms=$MediaLoadRooms", "media_load_profile=$MediaLoadProfile", "media_load_seconds=$MediaLoadSeconds",
          "media_load_mix=$MediaLoadMix", "media_churn_rounds=$MediaChurnRounds", "media_join_ramp_ms=$MediaJoinRampMs",
          "media_prepare_batch_delay_ms=$MediaPrepareBatchDelayMs",
          "media_defer_publish=$MediaDeferPublish",
          "media_graceful_leave=$MediaGracefulLeave",
          "media_room_source_clock=$MediaRoomSourceClock", "media_fixed_opus_rtp=$MediaFixedOpusRtp",
          "media_stagger_voice_clocks=$MediaStaggerVoiceClocks", "media_balance_node_profiles=$MediaBalanceNodeProfiles",
          "media_source_clock_seats=$MediaSourceClockSeats",
          "media_publish_spread_ms=$MediaPublishSpreadMs",
          "media_spread_room_publish=$MediaSpreadRoomPublish",
          "media_seat_join_parallel=$MediaSeatJoinParallel",
          "media_seat_publish_parallel=$MediaSeatPublishParallel",
          "media_control_threads=$(if ($MediaControlThreads) { $MediaControlThreads } else { 1 })",
          "media_identity_process_threads=$MediaIdentityProcessThreads",
          "media_capacity_profile=$MediaCapacityProfile",
          "media_udp_sockets_per_node=$(if ($MediaIcePortsPerNode) { 0 } else { $MediaUdpSockets })",
          "media_ice_ports_per_node=$MediaIcePortsPerNode",
          "media_load_workers=$MediaLoadWorkers", "media_node_go_procs=$MediaNodeGoProcs", "media_worker_go_procs=$MediaWorkerGoProcs",
          "media_load_independent=$([bool]$MediaLoadSshTarget)") |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
    }
  }
  $cargo = Join-Path $rustBin 'cargo.exe'
  Invoke-Check $cargo @('run','--locked','--offline','-p','syncwave-identity','--bin','identity-migrate') 'migration-identity.log'
  Invoke-Check $cargo @('run','--locked','--offline','-p','syncwave-collaboration','--bin','collaboration-migrate') 'migration-collaboration.log'
  if ($AuthorityIdentityRestart -or $MediaIdentityProcessThreads) {
    $identityBuild = @('build','--locked','--offline','-p','syncwave-identity','--bin','identity-server')
    if ($MediaIdentityProcessThreads) { $identityBuild += '--release' }
    Invoke-Check $cargo $identityBuild 'identity-build.log'
    "identity_build_profile=$identityProfile" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    "identity_server_sha256=$((Get-FileHash -LiteralPath $env:SYNCWAVE_RTC_IDENTITY_FIXTURE_BINARY).Hash)" |
      Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
  }
  if ($DesktopExecutable) {
    $realtimeBuild = @('build','--locked','--offline','-p','syncwave-realtime','--bin','realtime-gateway','--bin','realtime-rtc-router')
    if ($summaryDesktop) {
      $realtimeBuild += @('--bin','realtime-push')
      $env:SYNCWAVE_RTC_DESKTOP_SUMMARY = 'true'
      $env:SYNCWAVE_MESSAGE_PUSH_NATS_USER = 'realtime-push'
      $env:SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD = $pushNats
      $env:SYNCWAVE_RTC_PUSH_REDIS = "redis://realtime-push:$($pushRedis)@127.0.0.1:$redisPort/0"
    }
    Invoke-Check $cargo $realtimeBuild 'realtime-build.log'
    $env:SYNCWAVE_RTC_P1_CALL_DELIVERY = 'true'
    $env:SYNCWAVE_RTC_P1_CALL_REALTIME = 'true'
    $env:SYNCWAVE_RTC_P1_CALL_EVENTS = 'true'
    $env:SYNCWAVE_RTC_GATEWAY_NATS_PASSWORD = $gatewayNats
    $env:SYNCWAVE_RTC_ROUTER_NATS_PASSWORD = $routerNats
    $env:SYNCWAVE_RTC_HEALTH_REDIS = $env:SYNCWAVE_REDIS_URL
    $env:SYNCWAVE_RTC_REALTIME_REDIS = "redis://realtime:$($realtimeRedis)@127.0.0.1:$redisPort/0"
    $env:SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN = Secret
    $env:SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN = Secret
    $env:SYNCWAVE_OUTBOX_NATS_USER = 'outbox'
    $env:SYNCWAVE_OUTBOX_NATS_PASSWORD = $outboxNats
    $env:SYNCWAVE_OUTBOX_POLL_MS = '25'
    $env:SYNCWAVE_OUTBOX_BACKOFF_BASE_MS = '250'
    $env:SYNCWAVE_OUTBOX_BACKOFF_MAX_MS = '2000'
    $env:SYNCWAVE_OUTBOX_PUBLISH_TIMEOUT_MS = '500'
    $env:SYNCWAVE_OUTBOX_MAX_ATTEMPTS = '10'
    $env:SYNCWAVE_RTC_P0_NODE_A_CALLBACK_SECRET = Secret
    $env:SYNCWAVE_RTC_P0_NODE_B_CALLBACK_SECRET = Secret
    $env:SYNCWAVE_RTC_DESKTOP_GROUP = if ($DesktopScenario -eq 'group') { 'true' } else { 'false' }
    $env:SYNCWAVE_RTC_DESKTOP_VIDEO = if ($failoverScenario -or $drainScenario -or $weakTurnScenario -or $healthyDirectScenario -or $DesktopScenario -in @('direct','device-switch','screen-share','turn-tls','turn-tls-pinned')) { 'true' } else { 'false' }
    $env:SYNCWAVE_RTC_DESKTOP_SHARE = if ($DesktopScenario -eq 'screen-share') { 'true' } else { 'false' }
    $env:SYNCWAVE_RTC_DESKTOP_DEVICE_CHECK = if ($DesktopScenario -in @('devices','device-switch','physical-audio')) { 'true' } else { 'false' }
    $env:SYNCWAVE_RTC_DESKTOP_DEVICE_SWITCH = if ($DesktopScenario -eq 'device-switch') { 'true' } else { 'false' }
    $env:SYNCWAVE_RTC_DESKTOP_PHYSICAL_AUDIO = if ($DesktopScenario -eq 'physical-audio') { 'true' } else { 'false' }
    $env:SYNCWAVE_RTC_DESKTOP_TURN_MODE = $turnMode
    $env:SYNCWAVE_RTC_DESKTOP_RUST_TURN_PINNED_LEAF = ($DesktopScenario -eq 'turn-tls-pinned').ToString().ToLowerInvariant()
    $env:SYNCWAVE_RTC_DESKTOP_RUST_TURN_PROBE = $null
    if ($LatencyTrials) {
      $env:SYNCWAVE_RTC_DESKTOP_LATENCY_TRIALS = [string]$LatencyTrials
      $env:SYNCWAVE_RTC_DESKTOP_LATENCY_VIDEO_ONLY = $LatencyVideoOnly.ToString().ToLowerInvariant()
      @("latency_trials_per_kind=$LatencyTrials", "latency_video_only=$LatencyVideoOnly") |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      if ($LatencyExpireAccessAfter) {
        $env:SYNCWAVE_RTC_DESKTOP_LATENCY_EXPIRE_ACCESS_AFTER = $LatencyExpireAccessAfter
        "latency_expire_access_after=$LatencyExpireAccessAfter" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
    }
    if ($healthyDirectScenario) {
      $env:SYNCWAVE_RTC_DESKTOP_HEALTHY_DIRECT = 'true'
      'healthy_direct_ingress_ms=30' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($weakTurnScenario -or $healthyDirectScenario) {
      foreach ($observer in '../syncwave-web/tests/rtc-p0/weak-turn-link.mjs','../syncwave-web/tests/rtc-p0/weak-turn-setup.mjs','../syncwave-web/tests/rtc-p0/weak-latency-trials.mjs') {
        "$observer sha256=$((Get-FileHash -LiteralPath $observer).Hash)" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      }
    }
    if ($turnRestartScenario -or $weakTurnScenario -or $rustDesktopTurn) {
      $turnSource = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../rtc-r0/browser_peer_turn.go')).Path
      $livekitSource = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../../research/repos/livekit')).Path
      $revision = git -C $livekitSource rev-parse HEAD
      if ($LASTEXITCODE -ne 0 -or $revision -ne '8a74bad9688b94282ffb8f511a1f6645738886d1') { throw 'TURN fixture requires the pinned source module' }
      $env:GOTOOLCHAIN = 'go1.27.4'
      $env:GOPROXY = 'off'
      $turnProbe = Join-Path $work 'rtc-standalone-turn.exe'
      Invoke-Check 'go.exe' @('-C',$livekitSource,'build','-mod=readonly','-o',$turnProbe,$turnSource) 'turn-probe-build.log'
      "turn_probe_sha256=$((Get-FileHash -LiteralPath $turnProbe).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      if ($rustDesktopTurn) {
        $env:SYNCWAVE_RTC_DESKTOP_RUST_TURN_PROBE = $turnProbe
        'rust_desktop_issued_turn=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      } elseif ($turnRestartScenario) {
        $env:SYNCWAVE_RTC_DESKTOP_TURN_RESTART = $turnProbe
        $env:SYNCWAVE_RTC_DESKTOP_TURN_OUTAGE_MS = [string]$TurnOutageMs
        "turn_outage_ms=$TurnOutageMs" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
      } else {
        $env:SYNCWAVE_RTC_DESKTOP_TURN_WEAKNET = $turnProbe
        $env:SYNCWAVE_RTC_DESKTOP_TURN_WEAKNET_SEED = [string]$WeakTurnSeed
        $env:SYNCWAVE_RTC_DESKTOP_TURN_WARMUP = $WeakTurnWarmup
        @("weak_turn_seed=$WeakTurnSeed", "weak_turn_warmup=$WeakTurnWarmup") |
          Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        if ($WeakTurnNatRebind) {
          $env:SYNCWAVE_RTC_DESKTOP_TURN_NAT_REBIND = 'true'
          'weak_turn_nat_rebind=true' | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
        if ($CameraEnduranceCycles) {
          $env:SYNCWAVE_RTC_DESKTOP_CAMERA_ENDURANCE = [string]$CameraEnduranceCycles
          "camera_endurance_cycles=$CameraEnduranceCycles" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
        }
      }
    }
    if ($failoverScenario) {
      $env:SYNCWAVE_RTC_DESKTOP_FAILOVER = 'true'
      $env:SYNCWAVE_RTC_DESKTOP_FAILOVER_MUTED = ($DesktopScenario -eq 'failover-muted').ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_DESKTOP_FAILOVER_PARTITION = ($DesktopScenario -eq 'failover-partition').ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_P1_MEDIA_RECONCILE = 'true'
    }
    if ($drainScenario) {
      $env:SYNCWAVE_RTC_DESKTOP_DRAIN = 'true'
      $env:SYNCWAVE_RTC_DESKTOP_ENGINE_ROLLBACK = $mixedEngineScenario.ToString().ToLowerInvariant()
      $env:SYNCWAVE_RTC_P1_MEDIA_RECONCILE = 'true'
    }
    $env:SYNCWAVE_RTC_TURN_CERTIFICATE_DIRECTORY = $TurnCertificateDirectory
    $exchange = Join-Path $desktopTemp ('syncwave-rtc-group-exchange-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $exchange | Out-Null
    $env:SYNCWAVE_RTC_DESKTOP_EXCHANGE = $exchange
    if ($LatencyTrials) {
      "latency_exchange=$exchange" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($CameraEnduranceCycles) {
      "camera_endurance_exchange=$exchange" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($DependencyRestart) {
      $env:SYNCWAVE_RTC_DESKTOP_DEPENDENCY_RESTART = $DependencyRestart
      "dependency_restart=$DependencyRestart" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    if ($DependencyRestart -in @('Redis','JetStream')) {
      $target = if ($DependencyRestart -eq 'Redis') { $redisProcess } else { $natsProcess }
      $targetConfig = if ($DependencyRestart -eq 'Redis') { $redisAcl } else { $natsConfig }
      $targetArguments = if ($DependencyRestart -eq 'Redis') { $redisArguments } else { $natsArguments }
      $targetPort = if ($DependencyRestart -eq 'Redis') { $redisPort } else { $natsPort }
      $spec = @{pid=$target.Id; executable=$target.Path; started=$target.StartTime.ToUniversalTime().Ticks.ToString();
        config=$targetConfig; arguments=@($targetArguments); port=$targetPort} | ConvertTo-Json -Compress
      $restartScript = Join-Path $PSScriptRoot 'restart-desktop-dependency-windows.ps1'
      $dependencyJob = Start-Job -ArgumentList $restartScript,$DependencyRestart,$spec,$exchange,$evidence -ScriptBlock {
        param($script,$kind,$processSpec,$exchangePath,$evidencePath)
        & $script -Dependency $kind -ProcessSpec $processSpec -Exchange $exchangePath -EvidencePath $evidencePath
      }
    }
    foreach ($name in 'IDENTITY', 'COLLABORATION', 'GATEWAY') {
      $portEnvironment = "Env:\SYNCWAVE_RTC_DESKTOP_${name}_PORT"
      if (Test-Path -LiteralPath $portEnvironment) { Remove-Item -LiteralPath $portEnvironment }
    }
    $env:SYNCWAVE_RTC_DESKTOP_RUST_SFU = ([bool]$RustDesktopSfu -and !$mixedEngineScenario).ToString().ToLowerInvariant()
    $mediaHashes = @()
    if ($RustDesktopSfu) {
      Copy-Item -LiteralPath $RustDesktopSfu -Destination (Join-Path $exchange 'syncwave-sfu.exe')
      $mediaHashes += "rust_sfu_sha256=$((Get-FileHash -LiteralPath $RustDesktopSfu).Hash)"
    }
    if ($ProtectedLiveKit) {
      Copy-Item -LiteralPath $ProtectedLiveKit -Destination (Join-Path $exchange 'rtc-livekit-protected.exe')
      $mediaHashes += "livekit_sha256=$((Get-FileHash -LiteralPath $ProtectedLiveKit).Hash)"
    }
    Invoke-Check 'openssl.exe' @('req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=127.0.0.1',
      '-addext','subjectAltName=IP:127.0.0.1','-keyout',(Join-Path $exchange 'rtc-key.pem'),'-out',(Join-Path $exchange 'rtc-cert.pem')) 'cert.log'
    $web = (Resolve-Path -LiteralPath '../syncwave-web').Path
    $desktopJob = Start-Job -ArgumentList $web,$DesktopExecutable,$exchange,$desktopTemp,(Join-Path $evidence 'desktop.log') -ScriptBlock {
      param($webRoot,$executable,$exchange,$tempFolder,$logPath)
      Set-Location -LiteralPath $webRoot
      $env:TEMP = $tempFolder
      $env:TMP = $tempFolder
      [Console]::OutputEncoding = [Text.Encoding]::UTF8
      $env:SYNCWAVE_TEST_EXECUTABLE = $executable
      $env:SYNCWAVE_RTC_DESKTOP_EXCHANGE = $exchange
      node --test tests/rtc-audio-real.e2e.mjs *> $logPath
      Set-Content -LiteralPath (Join-Path $exchange 'node-exit.txt') $LASTEXITCODE
    }
    $originFile = Join-Path $exchange 'desktop-signal-origin.txt'
    $desktopSignal = $null
    for ($i = 0; $i -lt 300; $i++) {
      if (Test-Path -LiteralPath $originFile) {
        $candidate = Get-Content -LiteralPath $originFile -Raw
        if ($candidate -and $candidate.Trim() -match '^wss://127\.0\.0\.1:\d+$') {
          $desktopSignal = $candidate.Trim()
          break
        }
      }
      if ($desktopJob.State -in @('Failed','Stopped','Completed')) { break }
      Start-Sleep -Milliseconds 100
    }
    if (!$desktopSignal) { throw "The desktop fixture did not publish a valid loopback WSS relay address (job: $($desktopJob.State))" }
    $env:SYNCWAVE_RTC_DESKTOP_SIGNAL_ORIGIN = $desktopSignal
    if ($failoverScenario -or $drainScenario) {
      $standbyFile = Join-Path $exchange 'desktop-standby-signal-origin.txt'
      $standbySignal = $null
      for ($i = 0; $i -lt 300; $i++) {
        if (Test-Path -LiteralPath $standbyFile) {
          $candidate = (Get-Content -LiteralPath $standbyFile -Raw).Trim()
          if ($candidate -match '^wss://127\.0\.0\.1:\d+$' -and $candidate -ne $desktopSignal) {
            $standbySignal = $candidate
            break
          }
        }
        if ($desktopJob.State -in @('Failed','Stopped','Completed')) { break }
        Start-Sleep -Milliseconds 100
      }
      if (!$standbySignal) { throw 'The desktop failover fixture did not publish its standby signal address' }
      $env:SYNCWAVE_RTC_DESKTOP_STANDBY_SIGNAL_ORIGIN = $standbySignal
    }
    $asar = Join-Path (Split-Path -Parent $DesktopExecutable) 'resources/app.asar'
    @("desktop_scenario=$DesktopScenario", "asar_sha256=$((Get-FileHash -LiteralPath $asar).Hash)") + $mediaHashes |
      Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
  }
  if ($MediaLoadRooms) { netstat.exe -s -p udp *> (Join-Path $evidence 'windows-udp-before.log') }
  Invoke-Check $cargo $testArguments 'test.log'
  if ($RustSfuIceRestart -and @(Select-String -LiteralPath (Join-Path $evidence 'test.log') '^R1_V1_ICE_RESTART engine=(go|rust) ').Count -ne 2) {
    throw 'Both fixed SDKs must witness a new ICE generation and decoded media'
  }
  if ($RustSfuFullReconnect -and @(Select-String -LiteralPath (Join-Path $evidence 'test.log') '^R1_V1_JOIN_RESTARTED engine=(go|rust) ').Count -ne 2) {
    throw 'Both media processes must be restarted and both clients must recover decoded media'
  }
  if ($RustSfuH264Sps -and @(Select-String -LiteralPath (Join-Path $evidence 'test.log') '^R1_V1_H264_SPS engine=(go|rust) ').Count -ne 2) {
    throw 'Each engine must provide actual H.264 receiver SPS evidence'
  }
  if ($RustSfuH264AsymmetricHigh) {
    $results = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') '^R1_V1_H264_ASYMMETRY engine=(go|rust) ' | ForEach-Object {
      ($_.Line -replace '^R1_V1_H264_ASYMMETRY engine=(go|rust) ', '') | ConvertFrom-Json
    })
    if ($results.Count -ne 2 -or @($results | Where-Object { $_.publisher.asymmetric }).Count -ne 2) {
      throw 'Both engines must negotiate distinct native High levels in the publisher offer and answer'
    }
  }
  if ($RustSfuPionHighPublisher) {
    $nativeLog = Join-Path $evidence 'test.log'
    $nativeResults = @(Select-String -LiteralPath $nativeLog '^R1_V1_PION_HIGH_NEGOTIATION engine=(go|rust) ')
    if ($nativeResults.Count -ne 2) { throw 'Both engines must deliver decoded High video and log the actual SDP' }
    $cut = @(Select-String -LiteralPath $nativeLog '^R1_V1_PION_REVOKED_AT (?<ms>\d+)$')
    $egress = @(Select-String -LiteralPath $nativeLog '^SYNCWAVE_SFU_EGRESS_CLOSED port=\d+ last_rtp_ms=(?<ms>\d+)$')
    if ($cut.Count -ne 1 -or $egress.Count -ne 1) { throw 'Native publisher test must witness the one active Rust RTP egress' }
    $lastRtpAfterRevocation = [long]$egress[0].Matches[0].Groups['ms'].Value - [long]$cut[0].Matches[0].Groups['ms'].Value
    "pion_rust_last_egress_after_revocation_ms=$lastRtpAfterRevocation" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    if ($lastRtpAfterRevocation -gt 3000) { throw 'Native High RTP crossed the frozen revocation deadline' }
  }
  if ($RustSfuRtxRetry -and !(Select-String -Quiet -LiteralPath (Join-Path $evidence 'test.log') '^R1_V1_RTX_RETRY engine=rust ')) {
    throw 'The fixed SDK did not witness a second actual RTX packet'
  }
  if ($MediaFixedOpusRtp) {
    $checkedRooms = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^SYNCWAVE_RTC_FIXED_OPUS_RTP ')
    if ($checkedRooms.Count -lt $MediaLoadRooms * [Math]::Max(1, $MediaChurnRounds)) {
      throw 'The capacity worker did not exercise fixed Opus RTP'
    }
  }
  if ($MediaStaggerVoiceClocks) {
    $checkedRooms = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^SYNCWAVE_RTC_VOICE_CLOCK_PHASES ')
    if ($checkedRooms.Count -lt $MediaLoadRooms * $MediaChurnRounds) {
      throw 'The capacity worker did not exercise staggered voice clocks'
    }
  }
  if ($MediaLoadMix -and $ProtectedLiveKit -and
      (Split-Path -Leaf $ProtectedLiveKit) -in @('rtc-livekit-audio-fanout.exe', 'rtc-livekit-audio-fanout-worker.exe')) {
    if (!(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^SYNCWAVE_RTC_AUDIO_FANOUT_ACTIVE ' -Quiet)) {
      throw 'The candidate did not exercise group audio fanout'
    }
  }
  if ($MediaIcePortsPerNode) {
    $checkedRooms = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^SYNCWAVE_RTC_DEDICATED_ICE_ROUTE phase=before ')
    if ($checkedRooms.Count -lt $MediaLoadRooms * [Math]::Max(1, $MediaChurnRounds)) {
      throw 'The capacity worker did not verify the selected dedicated ICE routes'
    }
  }
  if ($ControlBudgetBackupRestore) {
    $restoreRedisPort = Free-Port
    $restoreNatsPort = Free-Port
    $restoreRedisData = Join-Path $work 'restored-redis'
    New-Item -ItemType Directory -Path $restoreRedisData | Out-Null
    $restoreRedisArguments = @('--bind','127.0.0.1','--port',$restoreRedisPort,'--dir',$restoreRedisData,
      '--appendonly','no','--aclfile',$redisAcl)
    $services += Start-Process redis-server.exe -ArgumentList $restoreRedisArguments -PassThru -WindowStyle Hidden `
      -RedirectStandardOutput (Join-Path $evidence 'restore-redis.log') -RedirectStandardError (Join-Path $evidence 'restore-redis-errors.log')
    Await-Port $restoreRedisPort $services[-1]

    $restoreNatsConfig = Join-Path $work 'restore-nats.conf'
    $restoreJetStream = (Join-Path $work 'restored-js').Replace('\','/')
    (Get-Content -Raw -LiteralPath $natsConfig).Replace("listen: 127.0.0.1:$natsPort", "listen: 127.0.0.1:$restoreNatsPort").Replace(
      (Join-Path $work 'js').Replace('\','/'), $restoreJetStream) | Set-Content -LiteralPath $restoreNatsConfig
    $services += Start-Process (Join-Path $native 'nats-server.exe') -ArgumentList @('-c',$restoreNatsConfig) -PassThru -WindowStyle Hidden `
      -RedirectStandardOutput (Join-Path $evidence 'restore-nats.log') -RedirectStandardError (Join-Path $evidence 'restore-nats-errors.log')
    Await-Port $restoreNatsPort $services[-1]
    $restoreArguments = @{
      WorkDirectory = $work; EvidencePath = $evidence; SourcePort = $pgPort
      RestorePort = Free-Port; CargoExecutable = $cargo; TestArguments = $testArguments
      RestoreRedisPort = $restoreRedisPort; RestoreNatsPort = $restoreNatsPort
      SequenceInitExecutable = Join-Path $env:CARGO_TARGET_DIR 'release/collaboration-message-seq-init.exe'
    }
    $restoreInputs = @((Join-Path $PSScriptRoot 'restore-control-backup-windows.ps1'),
      (Join-Path $env:CARGO_TARGET_DIR 'release/collaboration-server.exe'),
      (Join-Path $env:CARGO_TARGET_DIR 'release/collaboration-msgtransfer.exe'),
      (Join-Path $env:CARGO_TARGET_DIR 'release/collaboration-msgpersist.exe'),
      $restoreArguments.SequenceInitExecutable)
    foreach ($inputFile in $restoreInputs) {
      "$(Split-Path -Leaf $inputFile) sha256=$((Get-FileHash -LiteralPath $inputFile).Hash)" |
        Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    }
    & (Join-Path $PSScriptRoot 'restore-control-backup-windows.ps1') @restoreArguments
  }
  if ($ControlBudgetRounds) {
    $server = Join-Path $env:CARGO_TARGET_DIR 'release/collaboration-server.exe'
    "collaboration_server_sha256=$((Get-FileHash -LiteralPath $server).Hash)" |
      Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
  }
  if ($desktopJob) {
    $completed = Wait-Job -Job $desktopJob -Timeout 20
    $nodeExitFile = Join-Path $exchange 'node-exit.txt'
    if (!$completed -or !(Test-Path -LiteralPath $nodeExitFile)) { throw 'The packaged RTC test did not exit' }
    $nodeExit = [int](Get-Content -LiteralPath $nodeExitFile -Raw)
    if ($nodeExit -ne 0) {
      Get-Content -LiteralPath (Join-Path $evidence 'desktop.log') -Tail 30 | Write-Host
      throw "The packaged RTC test exited with $nodeExit"
    }
  }
  Get-Content -LiteralPath (Join-Path $evidence 'test.log') -Tail 17
  if ($RustSfuSimulcast) {
    $layerSettings = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^R1_V1_LAYER_SETTING engine=(go|rust) ')
    if ($layerSettings.Count -ne 4) { throw 'Both engines must exercise both actual SDK layer settings' }
  }
  if ($RustSfuShareCoexist) {
    $coexist = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^R1_V1_SHARE_COEXIST engine=(go|rust) ')
    $expected = if ($GoSfuAdaptiveReference -or ($RustSfuAdaptive -and $RustSfuSharePriority)) { 1 } else { 2 }
    if ($coexist.Count -ne $expected) { throw 'Each selected engine must exercise concurrent camera and screen capture' }
  }
  if ($RustSfuDataPolicy) {
    $arms = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern '^R1_V1_DATA_POLICY engine=(go|rust) ')
    if ($arms.Count -ne 2) { throw 'Both engines must exercise reliable and lossy data policy' }
  }
  if ($RustSfuAdaptive -and !$GoSfuPartitionFirst) {
    $measuredEngine = if ($GoSfuAdaptiveReference) { 'go' } else { 'rust' }
    $marker = if ($RustSfuSharePriority) { 'R1_V1_SHARE_PRIORITY' } else { 'R1_V1_ADAPTIVE' }
    $adaptive = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern "^$marker engine=$measuredEngine ")
    if ($adaptive.Count -ne 2) { throw 'The actual SDK must exercise automatic downswitch and recovery' }
  }
  if ($RustSfuPacingTrace) {
    $rates = @(Select-String -LiteralPath (Join-Path $evidence 'test.log') -Pattern 'SYNCWAVE_SFU_VIDEO_PACING target_bps=([1-9][0-9]*)' |
      ForEach-Object { [long]$_.Matches[0].Groups[1].Value } | Sort-Object -Unique)
    "r1_pacing_rates_bps=$($rates -join ',')" | Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
    if ($rates.Count -lt 2) { throw 'The actual Rust media path did not report two distinct TWCC-driven pacer targets' }
  }
  $testExit = 0
} finally {
  if ($RustSfuIssuedTurn) {
    $env:SYNCWAVE_RTC_R1_ISSUED_TURN_PORT = $null
    $env:SYNCWAVE_RTC_R1_ISSUED_TURN_SECRET = $null
  }
  if ($MediaLoadRooms) { netstat.exe -s -p udp *> (Join-Path $evidence 'windows-udp-after.log') }
  if ($desktopJob) { Stop-Job -Job $desktopJob; Remove-Job -Job $desktopJob }
  if ($dependencyJob) {
    Set-Content -LiteralPath (Join-Path $exchange 'dependency-stop-job') 'stop'
    if (!(Wait-Job -Job $dependencyJob -Timeout 10)) { Stop-Job -Job $dependencyJob; $testExit = 1 }
    if ($dependencyJob.State -ne 'Completed') { $testExit = 1 }
    Receive-Job -Job $dependencyJob -ErrorAction Continue *> (Join-Path $evidence 'dependency-job.log')
    Remove-Job -Job $dependencyJob
  }
  if ($resourceJob) {
    Set-Content -LiteralPath $resourceStop 'stop'
    if (!(Wait-Job -Job $resourceJob -Timeout 5)) { Stop-Job -Job $resourceJob }
    Receive-Job -Job $resourceJob *> (Join-Path $evidence 'media-resource-job.log')
    Remove-Job -Job $resourceJob
  }
  if ($services.Count -gt 0 -and (Test-Path -LiteralPath (Join-Path $pgData 'postmaster.pid'))) {
    & pg_ctl.exe stop -D $pgData -m fast -w *> (Join-Path $evidence 'postgres-stop.log')
  }
  foreach ($process in $services) { if (!$process.HasExited) { Stop-Process -Id $process.Id } }
  foreach ($file in @($redisAcl, $natsConfig, (Join-Path $work 'restore-nats.conf'), (Join-Path $work 'pg.pass'), (Join-Path $work 'provision.sql'),
    (Join-Path $work 'backup-history.json'))) {
    if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
  }
  if ($exchange) {
    if ($weakTurnScenario -or $healthyDirectScenario) {
      foreach ($name in 'weak-turn-observations.jsonl','latency-trials.jsonl','latency-authority.jsonl') {
        $samples = Join-Path $exchange $name
        if (Test-Path -LiteralPath $samples -PathType Leaf) { Copy-Item -LiteralPath $samples -Destination $evidence }
      }
    }
    foreach ($name in 'rtc-key.pem','desktop-ready.json','desktop-ready.pending') {
      $file = Join-Path $exchange $name
      if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
  }
  if ($traceEnabled -and (Test-Path -LiteralPath (Join-Path $pgData 'log'))) {
    try {
      & (Join-Path $PSScriptRoot 'collect-control-budget-sql-windows.ps1') -LogDirectory (Join-Path $pgData 'log') -EvidencePath $evidence
    } catch {
      $testExit = 1
      $_ | Out-String | Set-Content -LiteralPath (Join-Path $evidence 'sql-collection-error.log')
      Write-Host 'RTC SQL evidence collection failed. See sql-collection-error.log.'
    }
  }
  @("exit_code=$testExit", "finished_utc=$([DateTimeOffset]::UtcNow.ToString('o'))") |
    Add-Content -LiteralPath (Join-Path $evidence 'environment.txt')
  Pop-Location
}
exit $testExit
