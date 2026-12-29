param(
    [Parameter(Mandatory)][string]$EvidencePath,
    [switch]$Stock,
    [string]$WindowsBinaryDirectory,
    [switch]$NativeWindows,
    [switch]$CapacityProfileFixture,
    [switch]$CapacityEgressQueueFixture,
    [switch]$DirectDelayFixture,
    [switch]$EgressTraceFixture
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../research/repos/livekit')).Path
$revision = '8a74bad9688b94282ffb8f511a1f6645738886d1'
$checkedOut = git -C $repo rev-parse HEAD
if ($LASTEXITCODE -ne 0 -or $checkedOut -ne $revision) { throw "Expected LiveKit $revision" }
if (git -C $repo status --porcelain) { throw 'Expected clean pinned LiveKit checkout' }
$wsl = @('-d','Ubuntu-22.04','--exec')
if ($NativeWindows -and (!$IsWindows -or !$WindowsBinaryDirectory)) {
    throw 'A native build requires Windows and a WindowsBinaryDirectory'
}
if ($CapacityProfileFixture -and (!$NativeWindows -or $Stock)) {
    throw 'The capacity profile fixture requires an isolated native protected build'
}
if ($CapacityEgressQueueFixture -and !$CapacityProfileFixture) {
    throw 'The egress queue fixture requires the isolated capacity profile build'
}
if ($DirectDelayFixture -and (!$NativeWindows -or $Stock -or $CapacityProfileFixture)) {
    throw 'Healthy-direct delay requires the isolated native protected build without capacity probes'
}
if ($EgressTraceFixture -and (!$NativeWindows -or $Stock -or $CapacityProfileFixture -or $DirectDelayFixture)) {
    throw 'Media egress tracing requires its own isolated native protected build'
}
if (!$NativeWindows) {
    $source = wsl.exe @wsl wslpath -a $repo.Replace('\', '/')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve pinned upstream in WSL' }
}
$output = (New-Item -ItemType Directory -Path $EvidencePath -Force).FullName
$environment = Join-Path $output 'environment.txt'
$goImage = 'golang:1.27.4-alpine3.24@sha256:70bd7ddea8b6cbe5d6943cde279d6b67feb10cc924fb9100d1d8757c1575b280'
$binaryVolume = 'syncwave-rtc-identity-target-20261219'
$cache = @('--mount', 'type=volume,src=syncwave-rtc-go-mod-20261219,dst=/go/pkg/mod',
    '--mount', 'type=volume,src=syncwave-rtc-go-build-20261219,dst=/root/.cache/go-build')
$execution = @('--rm', '--network', 'none', '-e', 'GOPROXY=off', '-e', 'CGO_ENABLED=0',
    '--mount', "type=bind,src=$source,dst=/src,readonly",
    '--mount', "type=volume,src=$binaryVolume,dst=/binout")

$binary = if ($Stock) { 'rtc-livekit-stock' } else { 'rtc-livekit-protected' }
if ($CapacityProfileFixture) { $binary = 'rtc-livekit-capacity-profile' }
if ($CapacityEgressQueueFixture) { $binary = 'rtc-livekit-capacity-egress-queue' }
if ($DirectDelayFixture) { $binary = 'rtc-livekit-direct-delay' }
if ($EgressTraceFixture) { $binary = 'rtc-livekit-egress-trace' }
$binaryTarget = "/binout/$binary"
if ($WindowsBinaryDirectory) {
    $WindowsBinaryDirectory = (Resolve-Path -LiteralPath $WindowsBinaryDirectory).Path
    if ($NativeWindows) {
        $binaryTarget = Join-Path $WindowsBinaryDirectory "$binary.exe"
    } else {
        $windowsOut = wsl.exe @wsl wslpath -a $WindowsBinaryDirectory.Replace('\', '/')
        if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve the Windows candidate output' }
        $execution += @('-e', 'GOOS=windows', '-e', 'GOARCH=amd64', '--mount', "type=bind,src=$windowsOut,dst=/windows-out")
        $binaryTarget = "/windows-out/$binary.exe"
    }
}
$buildEnvironment = if ($NativeWindows) { 'Windows PowerShell', 'Go=1.27.4' } else { 'ubuntu=Ubuntu-22.04', "image=$goImage" }
@($buildEnvironment,"source=$revision", "stock=$Stock", "capacity_profile_fixture=$CapacityProfileFixture", "capacity_egress_queue_fixture=$CapacityEgressQueueFixture", "direct_delay_fixture=$DirectDelayFixture",
    "media_egress_trace_fixture=$EgressTraceFixture",
    "command=go build -trimpath -o $binaryTarget ./cmd/server",
    "started=$([DateTimeOffset]::UtcNow.ToString('o'))") | Set-Content -LiteralPath $environment -Encoding utf8
$overlayArgs = @()
$generated = @()
$sources = @{}

function Replace-CandidateAnchor([string]$Relative, [string]$Anchor, [string]$Replacement) {
    if (!$sources.ContainsKey($Relative)) {
        $sources[$Relative] = (Get-Content -LiteralPath (Join-Path $repo $Relative) -Raw).Replace("`r`n", "`n")
    }
    if ([regex]::Matches($sources[$Relative], [regex]::Escape($Anchor)).Count -ne 1) {
        throw "Unexpected candidate anchor in $Relative"
    }
    $sources[$Relative] = $sources[$Relative].Replace($Anchor, $Replacement)
}

$rc = 1
try {
    if (!$Stock) {
        if (!$NativeWindows) {
            $linuxCandidate = wsl.exe @wsl wslpath -a $PSScriptRoot.Replace('\', '/')
            if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve candidate package' }
            $linuxOutput = wsl.exe @wsl wslpath -a $output.Replace('\', '/')
            if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve build evidence directory' }
            $execution += @('--mount', "type=bind,src=$linuxCandidate,dst=/candidate,readonly",
                '--mount', "type=bind,src=$linuxOutput,dst=/evidence,readonly")
        }

        $serviceImport = '"github.com/livekit/livekit-server/pkg/service"'
        Replace-CandidateAnchor 'cmd/server/main.go' $serviceImport ($serviceImport + "`n`t" + '"github.com/livekit/livekit-server/pkg/sfu"')
        $startAnchor = "`t" + 'if url := conf.Trace.JaegerURL; url != "" {'
        $startup = @'
	if conf.Development || conf.Redis.IsConfigured() || conf.WebTransport.Port > 0 || conf.DebugHandler.Port > 0 {
		return fmt.Errorf("protected media candidate cannot run development, cluster routing, WebTransport or debug interfaces")
	}
	conf.Agents.Endpoints.Disabled = true
	conf.EnableDataTracks = false
	conf.EnableParticipantDataBlob = false
	conf.RTC.EnableWarp = false
	stopMedia, err := sfu.ConfigureSyncwaveRTC(ctx, os.Getenv("SYNCWAVE_RTC_AUTHORITY_URL"), os.Getenv("SYNCWAVE_RTC_AUTHORITY_TOKEN"))
	if err != nil {
		return err
	}
	defer stopMedia()
'@
        if ($CapacityProfileFixture) {
            $startup += "`n`t" + 'sfu.StartSyncwaveFixtureProfile(ctx)'
        }
        Replace-CandidateAnchor 'cmd/server/main.go' $startAnchor "$startup`n$startAnchor"
        $runAnchor = "`t" + 'return server.Start()'
        $observations = @'
	stopObservations, err := server.StartSyncwaveObservations(os.Getenv("SYNCWAVE_RTC_OBSERVATION_BIND"), os.Getenv("SYNCWAVE_RTC_OBSERVATION_TOKEN"), os.Getenv("SYNCWAVE_RTC_AUTHORITY_TOKEN"))
	if err != nil {
		return err
	}
	defer stopObservations()
'@
        Replace-CandidateAnchor 'cmd/server/main.go' $runAnchor "$observations`n$runAnchor"
        Replace-CandidateAnchor 'pkg/service/server.go' 'Handler: NewHTTPHandler(conf, keyProvider, tokenRevocationStore, mux, agentFront),' 'Handler: syncwaveSignalRoutes(NewHTTPHandler(conf, keyProvider, tokenRevocationStore, mux, agentFront)),'

        $rtcAnchor = "`t// Clients send connect parameters in the URL; WebSocket upgrades carry no"
        $admission = @'
	if code, err := authorizeSyncwaveRTC(r.Context(), GetGrants(r.Context())); err != nil {
		return "", routing.ParticipantInit{}, code, err
	}
'@
        Replace-CandidateAnchor 'pkg/service/rtcservice.go' $rtcAnchor "$admission`n`n$rtcAnchor"

        $resumeAnchor = "`t`t`tparticipant.GetLogger().Infow(`n`t`t`t`t" + '"resuming RTC session",'
        $resume = @'
			if err := sfu.ResumeSyncwaveRTCSession(ctx, participant.ID(), string(room.Name()), string(pi.Identity)); err != nil {
				return err
			}
'@
        Replace-CandidateAnchor 'pkg/service/roommanager.go' $resumeAnchor "$resume`n`n$resumeAnchor"
        $startSessionAnchor = "`tsid := livekit.ParticipantID(guid.New(utils.ParticipantPrefix))`n`tpLogger := rtc.LoggerWithParticipant("
        $startSession = @'
	sid := livekit.ParticipantID(guid.New(utils.ParticipantPrefix))
	if pi.Grants == nil || pi.Grants.Video == nil {
		return errors.New("missing verified RTC grant")
	}
	if err := sfu.StartSyncwaveRTCSession(ctx, sid, string(room.Name()), string(pi.Identity)); err != nil {
		return err
	}
	pi.Grants.Video.SetCanPublishData(false)
	mediaSessionJoined := false
	defer func() {
		if !mediaSessionJoined {
			sfu.CloseSyncwaveRTCSession(sid)
		}
	}()
	pLogger := rtc.LoggerWithParticipant(
'@
        Replace-CandidateAnchor 'pkg/service/roommanager.go' $startSessionAnchor $startSession
        $joinedAnchor = "`tvar participantServerClosers utils.Closers"
        Replace-CandidateAnchor 'pkg/service/roommanager.go' $joinedAnchor "`tmediaSessionJoined = true`n$joinedAnchor"
        $closeAnchor = "`tp.recordRTCState(reason)`n`n`tvar sessionDuration time.Duration"
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $closeAnchor "`tsfu.CloseSyncwaveRTCSession(p.ID())`n$closeAnchor"
        $publishAnchor = "`t" + 'if p.getPublishedTrackBySignalCid(req.Cid) != nil || p.getPublishedTrackBySdpCid(req.Cid) != nil || p.pendingTracks[req.Cid] != nil {'
        $publishGate = @'
	queued := p.getPublishedTrackBySignalCid(req.Cid) != nil || p.getPublishedTrackBySdpCid(req.Cid) != nil || p.pendingTracks[req.Cid] != nil
	if sfu.SyncwaveLimitedVideoSource(ti.Source) && (queued || !sfu.ReserveSyncwavePublication(p.ID(), livekit.TrackID(ti.Sid), ti.Source)) {
		p.pendingTracksLock.Unlock()
		p.pubLogger.Debugw("syncwave visual publication denied", "source", ti.Source.String(), "duplicateCid", queued)
		p.sendRequestResponse(&livekit.RequestResponse{
			Reason: livekit.RequestResponse_LIMIT_EXCEEDED,
			Message: "visual publication quota unavailable",
			Request: &livekit.RequestResponse_AddTrack{AddTrack: proto.CloneOf(req)},
		})
		return nil
	}
	if queued {
'@
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $publishAnchor $publishGate
        $pendingRelease = "`tp.addReleasedTrackCidsLocked(releasedCids)"
        $releaseGate = @'
	if sfu.SyncwaveLimitedVideoSource(released.Source) {
		sfu.ReleaseSyncwavePublication(p.ID(), trackID)
	}
'@
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $pendingRelease "$releaseGate`n$pendingRelease"
        $mediaAnchor = 'func (p *ParticipantImpl) addMediaTrack(signalCid string, ti *livekit.TrackInfo) *MediaTrack {'
        $activateGate = @'
	if !sfu.ActivateSyncwavePublication(p.ID(), livekit.TrackID(ti.Sid), ti.Source) {
		p.releasePendingTrackLocked(livekit.TrackID(ti.Sid))
		return nil
	}
'@
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $mediaAnchor "$mediaAnchor`n$activateGate"
        $mediaCall = "`t`tmt = p.addMediaTrack(signalCid, ti)"
        $mediaRejected = @'
		if mt == nil {
			p.pendingTracksLock.Unlock()
			return nil, false, false, ridsFromSdp
		}
'@
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $mediaCall "$mediaCall`n$mediaRejected"
        $migratedCall = "`tmt := p.addMediaTrack(cid, ti)"
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $migratedCall "$migratedCall`n`tif mt == nil {`n`t`treturn nil`n`t}"
        $mediaClose = "`ttrackID := livekit.TrackID(ti.Sid)`n`tmt.AddOnClose(func(isExpectedToResume bool) {"
        $releaseActive = @'
		if sfu.SyncwaveLimitedVideoSource(ti.Source) {
			sfu.ReleaseSyncwavePublication(p.ID(), trackID)
		}
'@
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $mediaClose "$mediaClose`n$releaseActive"
        $publisherAnswer = "`tanswer = p.configurePublisherAnswer(answer)`n`tp.pubLogger.Debugw(`n`t`t`"sending answer`","
        $publisherRetire = $publisherAnswer.Replace("`n`tp.pubLogger.Debugw(", "`n`tp.syncwaveRetireVisualTracks(answer)`n`tp.pubLogger.Debugw(")
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $publisherAnswer $publisherRetire
        $pendingType = "type pendingTrackInfo struct {"
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $pendingType "$pendingType`n`tsyncwaveVisualMIDs map[string]struct{}"
        $exactMediaCid = "`t`t`t`tif c.Cid == clientId {"
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $exactMediaCid "`t`t`t`tif c.Cid == clientId || c.SdpCid == clientId {"
        $fallbackTrack = "`t`t`t`tif ti.Type == kind {"
        Replace-CandidateAnchor 'pkg/rtc/participant.go' $fallbackTrack "`t`t`t`tif ti.Type == kind && !sfu.SyncwaveLimitedVideoSource(ti.Source) {"
        $trackAnchor = "`t`tSubID:              params.Subscriber.ID(),"
        Replace-CandidateAnchor 'pkg/rtc/subscribedtrack.go' $trackAnchor "$trackAnchor`n`t`tSyncwavePublisher:  params.MediaTrack.PublisherID(),"
        $downTrackAnchor = "`tSubID                          livekit.ParticipantID"
        Replace-CandidateAnchor 'pkg/sfu/downtrack.go' $downTrackAnchor "$downTrackAnchor`n`tSyncwavePublisher              livekit.ParticipantID"
        Replace-CandidateAnchor 'pkg/sfu/downtrack.go' 'd.writeStream = t.WriteStream()' 'd.writeStream = wrapSyncwaveRTCWriter(t.WriteStream(), d.params.SyncwavePublisher, d.params.SubID)'

        $suffix = [guid]::NewGuid().ToString('N').Substring(0, 10)
        $overlay = @{
            '/src/pkg/sfu/syncwave_protected_media.go' = '/candidate/protected_media.go'
            '/src/pkg/sfu/syncwave_protected_publications.go' = '/candidate/protected_publications.go'
            '/src/pkg/rtc/syncwave_protected_visual_sdp.go' = '/candidate/protected_visual_sdp.go'
            '/src/pkg/sfu/syncwave_lease_wire.go' = '/candidate/lease_authority.go'
            '/src/pkg/sfu/syncwave_lease_state.go' = '/candidate/lease_state.go'
            '/src/pkg/service/syncwave_protected_signaling.go' = '/candidate/protected_signaling.go'
            '/src/pkg/service/syncwave_protected_observations.go' = '/candidate/protected_observations.go'
        }
        if ($CapacityProfileFixture) {
            $overlay['/src/pkg/sfu/syncwave_capacity_profile_fixture.go'] = '/candidate/capacity_profile_fixture.go'
            $overlay['/src/pkg/sfu/buffer/syncwave_capacity_audio_buffer_fixture.go'] = '/candidate/capacity_audio_buffer_fixture.go'
            $overlay['/src/pkg/service/syncwave_capacity_room_profile_fixture.go'] = '/candidate/capacity_room_profile_fixture.go'
            $audioIngress = 'func (b *Buffer) ingestLocked(rawPkt []byte, rtpPacket *rtp.Packet, arrivalTime int64, isBuffered bool, isRTX bool) {'
            Replace-CandidateAnchor 'pkg/sfu/buffer/buffer.go' $audioIngress "$audioIngress`n`tif syncwaveFixtureAudioBuffer.enabled.Load() && b.codecType == webrtc.RTPCodecTypeAudio && !isBuffered && !isRTX && len(rtpPacket.Payload) != 0 {`n`t`tsyncwaveFixtureAudioBuffer.originalIngress.Add(1)`n`t}"
            $audioQueue = 'b.extPackets.PushBack(ep)'
            Replace-CandidateAnchor 'pkg/sfu/buffer/buffer_base.go' $audioQueue "if syncwaveFixtureAudioBuffer.enabled.Load() && b.codecType == webrtc.RTPCodecTypeAudio && len(ep.Packet.Payload) != 0 {`n`t`tsyncwaveFixtureAudioBuffer.queued.Add(1)`n`t}`n`t$audioQueue"
            $audioBucketMiss = 'packetNotFoundCount := b.packetNotFoundCount.Inc()'
            Replace-CandidateAnchor 'pkg/sfu/buffer/buffer_base.go' $audioBucketMiss "if syncwaveFixtureAudioBuffer.enabled.Load() && b.codecType == webrtc.RTPCodecTypeAudio && len(ep.Packet.Payload) != 0 {`n`t`t`trecordSyncwaveFixtureAudioBucketMiss(err, time.Duration(mono.UnixNano() - ep.Arrival))`n`t`t}`n`t`t$audioBucketMiss"
            $audioRead = 'dequeuedAt := mono.UnixNano()'
            Replace-CandidateAnchor 'pkg/sfu/receiver_base.go' $audioRead "$audioRead`n`t`tfixtureAudio := syncwaveFixtureAudioForward.enabled.Load() && r.Kind() == webrtc.RTPCodecTypeAudio && len(extPkt.Packet.Payload) != 0`n`t`tif fixtureAudio {`n`t`t`tsyncwaveFixtureAudioForward.read.Add(1)`n`t`t`tsyncwaveFixtureAudioForward.readWaitUS.Add(uint64(max((dequeuedAt - extPkt.Arrival) / 1000, 0)))`n`t`t}"
            $broadcastEnd = "`t`t// track delay/jitter"
            Replace-CandidateAnchor 'pkg/sfu/receiver_base.go' $broadcastEnd "`t`tif fixtureAudio {`n`t`t`tsyncwaveFixtureAudioForward.broadcastUS.Add(uint64(max((mono.UnixNano() - dequeuedAt) / 1000, 0)))`n`t`t}`n`n$broadcastEnd"
            $downtrackEntry = "func (d *DownTrack) WriteRTP(extPkt *buffer.ExtPacket, layer int32) int32 {`n`tif !d.writable.Load() {"
            $audioDowntrack = @'
func (d *DownTrack) WriteRTP(extPkt *buffer.ExtPacket, layer int32) int32 {
	fixtureAudio := syncwaveFixtureAudioForward.enabled.Load() && d.Kind() == webrtc.RTPCodecTypeAudio && len(extPkt.Packet.Payload) != 0
	if fixtureAudio {
		syncwaveFixtureAudioForward.offered.Add(1)
	}
	if !d.writable.Load() {
		if fixtureAudio {
			syncwaveFixtureAudioForward.notWritable.Add(1)
		}
'@
            Replace-CandidateAnchor 'pkg/sfu/downtrack.go' $downtrackEntry $audioDowntrack
            $audioTranslation = "tp, err := d.forwarder.GetTranslationParams(extPkt, layer)`n`tif tp.shouldDrop {"
            Replace-CandidateAnchor 'pkg/sfu/downtrack.go' $audioTranslation "$audioTranslation`n`t`tif fixtureAudio {`n`t`t`tsyncwaveFixtureAudioForward.translationDrop.Add(1)`n`t`t}"
            $boundWriter = 'wrapSyncwaveRTCWriter(t.WriteStream(), d.params.SyncwavePublisher, d.params.SubID)'
            Replace-CandidateAnchor 'pkg/sfu/downtrack.go' $boundWriter 'wrapSyncwaveRTCWriter(t.WriteStream(), d.params.SyncwavePublisher, d.params.SubID, d.Kind() == webrtc.RTPCodecTypeAudio)'
            $roomProfileStartup = @'
	defer stopObservations()
	stopRoomFixture, err := server.StartSyncwaveRoomFixture(ctx)
	if err != nil {
		return err
	}
	defer stopRoomFixture()
'@
            Replace-CandidateAnchor 'cmd/server/main.go' "`tdefer stopObservations()" $roomProfileStartup
            $roomSweepAnchor = 'func (r *RoomManager) CloseIdleRooms() {'
            Replace-CandidateAnchor 'pkg/service/roommanager.go' $roomSweepAnchor "$roomSweepAnchor`n`tfinishSweep := beginSyncwaveFixtureRoomSweep()`n`tdefer finishSweep()"
            $roomCloseAnchor = 'newRoom.OnClose(func(reason types.RoomCloseReason) {'
            Replace-CandidateAnchor 'pkg/service/roommanager.go' $roomCloseAnchor "$roomCloseAnchor`n`t`tsyncwaveFixtureRooms.callbackStarted.Add(1)"
            $roomInfoAnchor = "`t`troomInfo := newRoom.ToProto()"
            Replace-CandidateAnchor 'pkg/service/roommanager.go' $roomInfoAnchor "`t`tsyncwaveFixtureRooms.rpcClosed.Add(1)`n$roomInfoAnchor"
            $metricAnchor = "`t`tprometheus.RoomIncludedEnded(roomName)"
            Replace-CandidateAnchor 'pkg/service/roommanager.go' $metricAnchor "$metricAnchor`n`t`tsyncwaveFixtureRooms.metricEnded.Add(1)"
            $closedLog = 'newRoom.Logger().Infow("room closed")'
            Replace-CandidateAnchor 'pkg/service/roommanager.go' $closedLog "syncwaveFixtureRooms.stateDeleted.Add(1)`n`t`t$closedLog"
            $roomIdleAnchor = '// CloseIfEmpty closes the room if all participants had left, or it''s still empty past timeout'
            $roomIdleRead = @'
// SyncwaveFixtureIdleState is an aggregate-only diagnostic read.
func (r *Room) SyncwaveFixtureIdleState(now int64) string {
	if !r.lock.TryRLock() {
		return "room_lock_busy"
	}
	defer r.lock.RUnlock()
	if r.IsClosed() {
		return "closing"
	}
	if r.holds.Load() > 0 {
		return "held"
	}
	for _, participant := range r.participants {
		if !participant.IsDependent() {
			return "has_participant"
		}
	}
	if r.FirstJoinedAt() > 0 && r.LastLeftAt() > 0 {
		if now-r.LastLeftAt() >= int64(r.protoRoom.DepartureTimeout) {
			return "departure_due"
		}
		return "departure_wait"
	}
	if now-r.protoRoom.CreationTime >= int64(r.protoRoom.EmptyTimeout) {
		return "empty_due"
	}
	return "empty_wait"
}
'@
            Replace-CandidateAnchor 'pkg/rtc/room.go' $roomIdleAnchor "$roomIdleRead`n`n$roomIdleAnchor"
            $originalEnqueue = "`td.pacer.Enqueue(pacerPacket)`n`n`tif extPkt.IsKeyFrame {"
            $recordDispatch = @'
	if writer, ok := pacerPacket.WriteStream.(*syncwaveScopedWriter); ok && writer.fixtureProbe != nil {
		pacerPacket.SyncwaveFixtureOriginal = true
		writer.fixtureProbe.originalDispatched.Add(1)
	}
'@
            Replace-CandidateAnchor 'pkg/sfu/downtrack.go' $originalEnqueue "$recordDispatch`n$originalEnqueue"
            Replace-CandidateAnchor 'pkg/sfu/pacer/pacer.go' 'type Packet struct {' "type Packet struct {`n`tSyncwaveFixtureOriginal bool"
            $sendPacket = 'func (b *Base) SendPacket(p *Packet) (int, error) {'
            $observer = @'
type syncwaveFixtureOriginalObserver interface {
	SyncwaveFixtureOriginalStarted()
	SyncwaveFixtureOriginalCompleted(int, error)
}
'@
            $startSend = @'
	var original syncwaveFixtureOriginalObserver
	if p.SyncwaveFixtureOriginal {
		original, _ = p.WriteStream.(syncwaveFixtureOriginalObserver)
		if original != nil {
			original.SyncwaveFixtureOriginalStarted()
		}
	}
'@
            Replace-CandidateAnchor 'pkg/sfu/pacer/base.go' $sendPacket "$observer`n`n$sendPacket`n$startSend"
            $headerError = "`t`t" + 'b.logger.Errorw("patching rtp header extensions err", err)'
            $recordHeaderError = "`t`tif original != nil {`n`t`t`toriginal.SyncwaveFixtureOriginalCompleted(0, err)`n`t`t}"
            Replace-CandidateAnchor 'pkg/sfu/pacer/base.go' $headerError "$recordHeaderError`n$headerError"
            $write = "`twritten, err = p.WriteStream.WriteRTP(p.Header, p.Payload)"
            $recordResult = "`tif original != nil {`n`t`toriginal.SyncwaveFixtureOriginalCompleted(written, err)`n`t}"
            Replace-CandidateAnchor 'pkg/sfu/pacer/base.go' $write "$write`n$recordResult"
            $diagnosticMedia = (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'protected_media.go')).Replace("`r`n", "`n")
            $writerAnchors = @(
                'writer     webrtc.TrackLocalWriter',
                'output := &syncwaveScopedWriter{writer: writer}',
                'return output.writer.WriteRTP(header, payload)',
                'return output.writer.Write(packet)',
                'node.renewSessions(ctx, shard)',
                '_ = node.client.Renew(ctx, checks)',
                'wrapSyncwaveRTCWriter(writer webrtc.TrackLocalWriter, publisher, subscriber livekit.ParticipantID)',
                'ticker := time.NewTicker(syncwaveRenewalInterval)',
                'case <-ticker.C:'
            )
            foreach ($anchor in $writerAnchors) {
                if ([regex]::Matches($diagnosticMedia, [regex]::Escape($anchor)).Count -ne 1) { throw "Unexpected capacity writer anchor $anchor" }
            }
            $deniedWriterReturn = "`t`treturn 0, nil"
            if ([regex]::Matches($diagnosticMedia, [regex]::Escape($deniedWriterReturn)).Count -ne 2) { throw 'Expected two protected writer denial paths' }
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[0], $writerAnchors[0] + "`n`tfixtureProbe *syncwaveFixtureWriterProbe")
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[1], 'output := &syncwaveScopedWriter{writer: writer, fixtureProbe: newSyncwaveFixtureWriterProbe(audio)}')
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[6], 'wrapSyncwaveRTCWriter(writer webrtc.TrackLocalWriter, publisher, subscriber livekit.ParticipantID, audio bool)')
            $diagnosticMedia = $diagnosticMedia.Replace($deniedWriterReturn, "`t`toutput.fixtureProbe.recordDenied(output.publisher, output.subscriber, now)`n$deniedWriterReturn")
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[2], "n, err := output.writer.WriteRTP(header, payload)`n`toutput.fixtureProbe.recordWrite(n, err)`n`treturn n, err")
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[3], "n, err := output.writer.Write(packet)`n`toutput.fixtureProbe.recordWrite(n, err)`n`treturn n, err")
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[7], "$($writerAnchors[7])`n`tpreviousRoundFinished := time.Now()")
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[8], 'case scheduled := <-ticker.C:')
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[4], "started := time.Now()`n`t`t`tnode.renewSessions(ctx, shard)`n`t`t`tfinished := time.Now()`n`t`t`trecordFixtureRenewalRound(scheduled, previousRoundFinished, started, finished)`n`t`t`tpreviousRoundFinished = finished")
            $diagnosticMedia = $diagnosticMedia.Replace($writerAnchors[5], "started := time.Now()`n`t`terr := node.client.Renew(ctx, checks)`n`t`trecordFixtureRenewalBatch(time.Since(started), len(checks), err)")
            $sources['pkg/sfu/syncwave_protected_media.go'] = $diagnosticMedia
            $authorityPath = 'pkg/sfu/syncwave_lease_wire.go'
            $sources[$authorityPath] = (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'lease_authority.go')).Replace("`r`n", "`n")
            $startRequest = 'response, err := authority.client.Do(request)'
            $traceRequest = @'
trace := newFixtureRenewalHTTP(started)
	if trace != nil {
		request = trace.attach(request)
		defer trace.finish()
	}
	response, err := authority.client.Do(request)
	trace.mark(fixtureRenewalHeadersRead, err == nil)
'@
            Replace-CandidateAnchor $authorityPath $startRequest $traceRequest.TrimEnd()
            $readBody = 'data, err := io.ReadAll(io.LimitReader(response.Body, p0MaxAuthorityResponse+1))'
            Replace-CandidateAnchor $authorityPath $readBody "$readBody`n`ttrace.mark(fixtureRenewalBodyRead, err == nil)"
            $settle = 'renewal.Lease.settleRenewal(revisions[index], permittedUntil)'
            Replace-CandidateAnchor $authorityPath "$settle`n`t}" "$settle`n`t}`n`ttrace.mark(fixtureRenewalSettled, true)"
            $requestFailure = 'return errors.New("RTC authority unavailable")'
            Replace-CandidateAnchor $authorityPath $requestFailure "trace.recordFailure(err)`n`t`t$requestFailure"
            $diagnosticLease = (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'lease_state.go')).Replace("`r`n", "`n")
            $leaseAnchors = @('closed   bool', 'lease.deadline.Store(deadline)', 'lease.deadline.Store(nil)')
            foreach ($anchor in $leaseAnchors) {
                if ([regex]::Matches($diagnosticLease, [regex]::Escape($anchor)).Count -ne 1) { throw "Unexpected capacity lease anchor $anchor" }
            }
            $diagnosticLease = $diagnosticLease.Replace($leaseAnchors[0], $leaseAnchors[0] + "`n`tfixtureNullReason atomic.Uint32")
            $diagnosticLease = $diagnosticLease.Replace($leaseAnchors[1], "if deadline == nil {`n`t`t`tlease.fixtureNullReason.Store(uint32(fixtureLeaseDenied))`n`t`t}`n`t`tlease.deadline.Store(deadline)")
            $diagnosticLease = $diagnosticLease.Replace($leaseAnchors[2], "lease.fixtureNullReason.Store(uint32(fixtureLeaseClosed))`n`tlease.deadline.Store(nil)")
            $sources['pkg/sfu/syncwave_lease_state.go'] = $diagnosticLease
            "capacity_profile_fixture.go sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'capacity_profile_fixture.go')).Hash)" |
                Add-Content -LiteralPath $environment
            "capacity_room_profile_fixture.go sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'capacity_room_profile_fixture.go')).Hash)" |
                Add-Content -LiteralPath $environment
            "capacity_audio_buffer_fixture.go sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'capacity_audio_buffer_fixture.go')).Hash)" |
                Add-Content -LiteralPath $environment
        }
        if ($CapacityEgressQueueFixture) {
            $overlay['/src/pkg/sfu/pacer/syncwave_capacity_egress_queue.go'] = '/candidate/capacity_egress_queue_fixture.go'
            $overlay['/src/pkg/sfu/pacer/syncwave_capacity_egress_queue_test.go'] = '/candidate/capacity_egress_queue_fixture_test.go'
            Replace-CandidateAnchor 'pkg/rtc/transport.go' 't.pacer = pacer.NewPassThrough(params.Logger, nil)' 't.pacer = pacer.NewSyncwaveFixtureEgress(params.Logger)'
            $originalBase = (Get-Content -LiteralPath (Join-Path $repo 'pkg/sfu/pacer/base.go') -Raw).Replace("`r`n", "`n")
            $release = [regex]::Match($originalBase, '(?ms)^\tdefer func\(\) \{\n(?<body>.*?)^\t\}\(\)')
            if (!$release.Success -or !$release.Groups['body'].Value.Contains('PacketFactory.Put(p)')) { throw 'Cannot extract pinned pacer packet release' }
            $releaseBody = [regex]::Replace($release.Groups['body'].Value, '(?m)^\t', '')
            Replace-CandidateAnchor 'pkg/sfu/pacer/base.go' $release.Value "`tdefer releaseSyncwaveFixturePacket(p)"
            $send = 'func (b *Base) SendPacket(p *Packet) (int, error) {'
            Replace-CandidateAnchor 'pkg/sfu/pacer/base.go' $send "func releaseSyncwaveFixturePacket(p *Packet) {`n$releaseBody}`n`n$send"
            $profileSource = (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'capacity_profile_fixture.go') -Raw).Replace("`r`n", "`n")
            $profileSource = $profileSource.Replace('"github.com/livekit/livekit-server/pkg/sfu/buffer"', "`"github.com/livekit/livekit-server/pkg/sfu/buffer`"`n`t`"github.com/livekit/livekit-server/pkg/sfu/pacer`"")
            $sources['pkg/sfu/syncwave_capacity_profile_fixture.go'] = $profileSource
            $snapshotField = 'type fixtureWriteSnapshot struct {'
            Replace-CandidateAnchor 'pkg/sfu/syncwave_capacity_profile_fixture.go' $snapshotField ($snapshotField + "`n`t" + 'EgressQueue pacer.SyncwaveFixtureEgressCounts `json:"egress_queue"`')
            $snapshotInit = 'snapshot := fixtureWriteSnapshot{'
            Replace-CandidateAnchor 'pkg/sfu/syncwave_capacity_profile_fixture.go' $snapshotInit "$snapshotInit`n`t`tEgressQueue: pacer.SyncwaveFixtureEgressSnapshot(),"
            foreach ($file in 'capacity_egress_queue_fixture.go', 'capacity_egress_queue_fixture_test.go') {
                "$file sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot $file)).Hash)" | Add-Content -LiteralPath $environment
            }
        }
        if ($DirectDelayFixture) {
            $rtcConfigAnchor = "`t// we don't want to use active TCP on a server, clients should be dialing"
            $install = @'
	if err := installSyncwaveDirectDelayFixture(webRTCConfig); err != nil {
		return nil, err
	}
'@
            Replace-CandidateAnchor 'pkg/rtc/config.go' $rtcConfigAnchor "$install`n`n$rtcConfigAnchor"
            foreach ($file in 'direct_delay_fixture.go','direct_delay_packet_fixture.go') {
                $overlay["/src/pkg/rtc/syncwave_$file"] = "/candidate/$file"
                "$file sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot $file)).Hash)" | Add-Content -LiteralPath $environment
            }
        }
        if ($EgressTraceFixture) {
            $rtcConfigAnchor = "`t// we don't want to use active TCP on a server, clients should be dialing"
            $install = @'
	if err := installSyncwaveEgressTrace(webRTCConfig); err != nil {
		return nil, err
	}
'@
            Replace-CandidateAnchor 'pkg/rtc/config.go' $rtcConfigAnchor "$install`n`n$rtcConfigAnchor"
            $file = 'media_egress_trace_fixture.go'
            $overlay["/src/pkg/rtc/syncwave_$file"] = "/candidate/$file"
            "$file sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot $file)).Hash)" | Add-Content -LiteralPath $environment
        }
        foreach ($item in $sources.GetEnumerator()) {
            $file = ".candidate-$suffix-$(Split-Path -Leaf $item.Key)"
            $path = Join-Path $output $file
            Set-Content -LiteralPath $path -Value $item.Value -Encoding utf8
            $generated += $path
            $overlay["/src/$($item.Key)"] = "/evidence/$file"
        }
        $overlayPath = Join-Path $output "candidate-overlay.json"
        if ($NativeWindows) {
            $nativeOverlay = @{}
            foreach ($entry in $overlay.GetEnumerator()) {
                $relative = $entry.Key.Substring('/src/'.Length)
                $target = if ($entry.Value.StartsWith('/candidate/')) {
                    Join-Path $PSScriptRoot ($entry.Value.Substring('/candidate/'.Length))
                } else {
                    Join-Path $output ($entry.Value.Substring('/evidence/'.Length))
                }
                $nativeOverlay[(Join-Path $repo $relative)] = $target
            }
            $overlay = $nativeOverlay
        }
        @{ Replace = $overlay } | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath $overlayPath -Encoding utf8
        $overlayArgs = @(if ($NativeWindows) { "-overlay=$overlayPath" } else { '-overlay=/evidence/candidate-overlay.json' })
        $hashes = foreach ($file in 'protected_media.go', 'protected_publications.go', 'protected_visual_sdp.go', 'protected_signaling.go', 'protected_observations.go', 'lease_authority.go', 'lease_state.go') {
            "$file sha256=$((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot $file)).Hash)"
        }
        $hashes | Add-Content -LiteralPath $environment
    }
    if ($NativeWindows) {
        $env:GOTOOLCHAIN = 'go1.27.4'
        $env:GOPROXY = 'off'
        $env:CGO_ENABLED = '0'
        $env:GOOS = 'windows'
        $env:GOARCH = 'amd64'
        if ($CapacityEgressQueueFixture) {
            go.exe -C $repo test @overlayArgs -count=1 -run '^TestSyncwaveFixtureEgress' -v ./pkg/sfu/pacer *> (Join-Path $output 'egress-queue-tests.log')
            $rc = $LASTEXITCODE
            if ($rc -ne 0) {
                Get-Content -LiteralPath (Join-Path $output 'egress-queue-tests.log') -Tail 35
                exit $rc
            }
        }
        go.exe -C $repo build @overlayArgs -trimpath -o $binaryTarget ./cmd/server *> (Join-Path $output 'build.log')
        $rc = $LASTEXITCODE
    } else {
        wsl.exe @wsl docker run @execution @cache -w /src $goImage go build @overlayArgs -trimpath -o $binaryTarget ./cmd/server *> (Join-Path $output 'build.log')
        $rc = $LASTEXITCODE
    }
    if ($rc -ne 0) {
        Get-Content -LiteralPath (Join-Path $output 'build.log') -Tail 30
    } elseif ($WindowsBinaryDirectory) {
        "binary_sha256=$((Get-FileHash -LiteralPath (Join-Path $WindowsBinaryDirectory "$binary.exe")).Hash)" | Add-Content -LiteralPath $environment
        'target=windows/amd64' | Add-Content -LiteralPath $environment
    } else {
        $checksum = wsl.exe @wsl docker run --rm --network none --mount "type=volume,src=$binaryVolume,dst=/binout,readonly" $goImage sha256sum "/binout/$binary"
        $rc = $LASTEXITCODE
        if ($rc -eq 0) { "binary_sha256=$checksum" | Add-Content -LiteralPath $environment }
    }
} finally {
    @("exit_code=$rc","finished=$([DateTimeOffset]::UtcNow.ToString('o'))") | Add-Content -LiteralPath $environment
    foreach ($file in $generated) { Remove-Item -LiteralPath $file }
}
exit $rc
