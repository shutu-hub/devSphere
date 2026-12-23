package rtcr0

import (
	"bufio"
	"context"
	"errors"
	"net/http"
	"os"
	"os/exec"
	"strings"
	"testing"
	"time"

	"github.com/livekit/livekit-server/pkg/telemetry/prometheus"
	testclient "github.com/livekit/livekit-server/test/client"
	"github.com/livekit/protocol/auth"
	"github.com/livekit/protocol/livekit"
	"github.com/stretchr/testify/require"
	"github.com/twitchtv/twirp"
)

func TestRustRoomServiceReads(t *testing.T) {
	endpoint := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE")
	require.NotEmpty(t, endpoint)
	httpClient := &http.Client{Timeout: 4 * time.Second}
	clients := []struct {
		encoding string
		client   livekit.RoomService
	}{
		{"protobuf", livekit.NewRoomServiceProtobufClient(endpoint, httpClient)},
		{"json", livekit.NewRoomServiceJSONClient(endpoint, httpClient)},
	}
	for _, entry := range clients {
		t.Run(entry.encoding, func(t *testing.T) { verifyRustRoomServiceReads(t, httpClient, entry.client) })
	}
}

func verifyRustRoomServiceReads(t *testing.T, httpClient *http.Client, client livekit.RoomService) {
	public := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_PUBLIC")
	key := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_KEY")
	secret := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_SECRET")
	room := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_NAME")
	identity := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_IDENTITY")
	mediaToken := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_MEDIA_GRANT")
	phase := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_PHASE")
	require.NotEmpty(t, room)
	ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
	defer cancel()
	withToken := func(token string) context.Context {
		requestCtx, err := twirp.WithHTTPRequestHeaders(ctx, http.Header{"Authorization": {"Bearer " + token}})
		require.NoError(t, err)
		return requestCtx
	}
	withGrant := func(grant *auth.VideoGrant) context.Context {
		token, err := auth.NewAccessToken(key, secret).SetVideoGrant(grant).SetValidFor(time.Minute).ToJWT()
		require.NoError(t, err)
		return withToken(token)
	}
	admin := withGrant(&auth.VideoGrant{RoomAdmin: true, Room: room})
	other := withGrant(&auth.VideoGrant{RoomAdmin: true, Room: room + "_unrelated"})
	lister := withGrant(&auth.VideoGrant{RoomList: true})
	media := withToken(mediaToken)
	lookup := &livekit.RoomParticipantIdentity{Room: room, Identity: identity}
	listReq := &livekit.ListParticipantsRequest{Room: room}

	participants, err := client.ListParticipants(admin, listReq)
	require.NoError(t, err)
	if phase == "revoked" {
		require.Len(t, participants.Participants, 1)
		require.NotEqual(t, identity, participants.Participants[0].Identity)
		_, err = client.GetParticipant(admin, lookup)
		requireTwirpCode(t, err, twirp.NotFound)
		t.Log("RoomService independently observed authoritative seat removal")
		return
	}
	require.Equal(t, "connected", phase)
	require.Len(t, participants.Participants, 2)
	sids := map[string]string{}
	for _, participant := range participants.Participants {
		require.Equal(t, livekit.ParticipantInfo_ACTIVE, participant.State)
		require.NotEmpty(t, participant.Sid)
		sids[participant.Identity] = participant.Sid
	}
	member, err := client.GetParticipant(admin, lookup)
	require.NoError(t, err)
	require.Equal(t, sids[identity], member.Sid)
	require.NotEmpty(t, member.Tracks)
	_, err = client.GetParticipant(admin, &livekit.RoomParticipantIdentity{Room: room, Identity: "missing"})
	requireTwirpCode(t, err, twirp.NotFound)
	rooms, err := client.ListRooms(lister, &livekit.ListRoomsRequest{Names: []string{room}})
	require.NoError(t, err)
	require.Len(t, rooms.Rooms, 1)
	require.Equal(t, room, rooms.Rooms[0].Name)
	require.NotEmpty(t, rooms.Rooms[0].Sid)
	require.EqualValues(t, 2, rooms.Rooms[0].NumParticipants)
	rooms, err = client.ListRooms(lister, &livekit.ListRoomsRequest{Names: []string{room + "_unrelated"}})
	require.NoError(t, err)
	require.Empty(t, rooms.Rooms)
	_, err = client.ListParticipants(other, listReq)
	requireUnauthenticated(t, err)
	_, err = client.ListParticipants(lister, listReq)
	requireUnauthenticated(t, err)
	_, err = client.ListRooms(admin, &livekit.ListRoomsRequest{})
	requireUnauthenticated(t, err)
	_, err = client.ListRooms(media, &livekit.ListRoomsRequest{})
	requireUnauthenticated(t, err)
	_, err = client.ListParticipants(media, listReq)
	requireUnauthenticated(t, err)
	_, err = client.GetParticipant(media, lookup)
	requireUnauthenticated(t, err)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, public+"/twirp/livekit.RoomService/ListRooms", http.NoBody)
	require.NoError(t, err)
	response, err := httpClient.Do(req)
	require.NoError(t, err)
	defer response.Body.Close()
	require.Equal(t, http.StatusNotFound, response.StatusCode)
	t.Log("Official Twirp client verified local room and participants, live tracks and scope isolation")
}

func TestRoomServiceReference(t *testing.T) {
	endpoint := os.Getenv("SYNCWAVE_RTC_R0_STOCK_URL")
	key := os.Getenv("SYNCWAVE_RTC_R0_API_KEY")
	secret := os.Getenv("SYNCWAVE_RTC_R0_API_SECRET")
	if endpoint == "" || key == "" || secret == "" {
		t.Fatal("isolated stock LiveKit endpoint and credentials are required")
	}
	const room = "syncwave-r0-reference"
	const target = "unconnected"
	client := livekit.NewRoomServiceJSONClient(endpoint, &http.Client{Timeout: 12 * time.Second})
	ctx, cancel := context.WithTimeout(context.Background(), 40*time.Second)
	defer cancel()
	withGrant := func(grant *auth.VideoGrant) context.Context {
		token, err := auth.NewAccessToken(key, secret).SetIdentity("syncwave-r0-probe").
			SetVideoGrant(grant).SetValidFor(time.Minute).ToJWT()
		if err != nil {
			t.Fatal(err)
		}
		authorized, err := twirp.WithHTTPRequestHeaders(ctx, http.Header{"Authorization": {"Bearer " + token}})
		if err != nil {
			t.Fatal(err)
		}
		return authorized
	}
	guest := withGrant(&auth.VideoGrant{RoomJoin: true, Room: room})
	admin := withGrant(&auth.VideoGrant{RoomCreate: true, RoomList: true, RoomAdmin: true, Room: room})
	otherRoomAdmin := withGrant(&auth.VideoGrant{RoomAdmin: true, Room: "syncwave-r0-other"})
	crossRoomAdmin := withGrant(&auth.VideoGrant{RoomAdmin: true, Room: room, DestinationRoom: "syncwave-r0-other"})
	sameRoomAdmin := withGrant(&auth.VideoGrant{RoomAdmin: true, Room: room, DestinationRoom: room})
	created, err := client.CreateRoom(admin, &livekit.CreateRoomRequest{Name: room, EmptyTimeout: 60})
	if err != nil || created.GetName() != room || created.GetSid() == "" {
		t.Fatalf("create: %v", err)
	}
	participant := &livekit.RoomParticipantIdentity{Room: room, Identity: target}
	calls := []struct {
		name string
		call func(context.Context) error
	}{
		{"CreateRoom", func(c context.Context) error {
			_, err := client.CreateRoom(c, &livekit.CreateRoomRequest{Name: room})
			return err
		}},
		{"ListRooms", func(c context.Context) error {
			_, err := client.ListRooms(c, &livekit.ListRoomsRequest{Names: []string{room}})
			return err
		}},
		{"DeleteRoom", func(c context.Context) error {
			_, err := client.DeleteRoom(c, &livekit.DeleteRoomRequest{Room: room})
			return err
		}},
		{"ListParticipants", func(c context.Context) error {
			_, err := client.ListParticipants(c, &livekit.ListParticipantsRequest{Room: room})
			return err
		}},
		{"GetParticipant", func(c context.Context) error {
			_, err := client.GetParticipant(c, participant)
			return err
		}},
		{"RemoveParticipant", func(c context.Context) error {
			_, err := client.RemoveParticipant(c, participant)
			return err
		}},
		{"MutePublishedTrack", func(c context.Context) error {
			_, err := client.MutePublishedTrack(c, &livekit.MuteRoomTrackRequest{Room: room, Identity: target, TrackSid: "TR_unconnected", Muted: true})
			return err
		}},
		{"UpdateParticipant", func(c context.Context) error {
			_, err := client.UpdateParticipant(c, &livekit.UpdateParticipantRequest{Room: room, Identity: target, Metadata: "reference"})
			return err
		}},
		{"UpdateSubscriptions", func(c context.Context) error {
			_, err := client.UpdateSubscriptions(c, &livekit.UpdateSubscriptionsRequest{Room: room, Identity: target, TrackSids: []string{"TR_unconnected"}, Subscribe: true})
			return err
		}},
		{"SendData", func(c context.Context) error {
			_, err := client.SendData(c, &livekit.SendDataRequest{Room: room, Data: []byte("reference")})
			return err
		}},
		{"UpdateRoomMetadata", func(c context.Context) error {
			_, err := client.UpdateRoomMetadata(c, &livekit.UpdateRoomMetadataRequest{Room: room, Metadata: "reference"})
			return err
		}},
		{"ForwardParticipant", func(c context.Context) error {
			_, err := client.ForwardParticipant(c, &livekit.ForwardParticipantRequest{Room: room, Identity: target, DestinationRoom: "syncwave-r0-other"})
			return err
		}},
		{"MoveParticipant", func(c context.Context) error {
			_, err := client.MoveParticipant(c, &livekit.MoveParticipantRequest{Room: room, Identity: target, DestinationRoom: "syncwave-r0-other"})
			return err
		}},
		{"PerformRpc", func(c context.Context) error {
			_, err := client.PerformRpc(c, &livekit.PerformRpcRequest{Room: room, DestinationIdentity: target, Method: "reference", Payload: "reference"})
			return err
		}},
	}
	for _, method := range calls {
		t.Run(method.name+"/participant_denied", func(t *testing.T) {
			requireUnauthenticated(t, method.call(guest))
		})
	}
	t.Run("other_room_admin_denied", func(t *testing.T) {
		_, err := client.ListParticipants(otherRoomAdmin, &livekit.ListParticipantsRequest{Room: room})
		requireUnauthenticated(t, err)
	})
	t.Run("room_lifecycle", func(t *testing.T) {
		listed, err := client.ListRooms(admin, &livekit.ListRoomsRequest{Names: []string{room}})
		if err != nil || len(listed.GetRooms()) != 1 || listed.GetRooms()[0].GetSid() != created.GetSid() {
			t.Fatalf("list created: %v", err)
		}
		participants, err := client.ListParticipants(admin, &livekit.ListParticipantsRequest{Room: room})
		if err != nil || len(participants.GetParticipants()) != 0 {
			t.Fatalf("list empty participants: %v", err)
		}
		if _, err := client.DeleteRoom(admin, &livekit.DeleteRoomRequest{Room: room}); err != nil {
			t.Fatalf("delete: %v", err)
		}
		listed, err = client.ListRooms(admin, &livekit.ListRoomsRequest{Names: []string{room}})
		if err != nil || len(listed.GetRooms()) != 0 {
			t.Fatalf("list after delete: %v", err)
		}
	})
	t.Run("connected_participant_lifecycle", func(t *testing.T) {
		verifyConnectedRoom(t, admin, client, endpoint, key, secret, room)
	})
	t.Run("cross_room_guards", func(t *testing.T) {
		_, err := client.CreateRoom(admin, &livekit.CreateRoomRequest{Name: room, EmptyTimeout: 60})
		require.NoError(t, err)
		t.Cleanup(func() { _, _ = client.DeleteRoom(admin, &livekit.DeleteRoomRequest{Room: room}) })
		peer := referencePeer(t, endpoint, key, secret, room, "reference-publisher")
		verifyCrossRoomGuards(t, client, admin, sameRoomAdmin, crossRoomAdmin, room)
		current, err := client.GetParticipant(admin, &livekit.RoomParticipantIdentity{Room: room, Identity: "reference-publisher"})
		require.NoError(t, err)
		require.Equal(t, string(peer.ID()), current.GetSid())
	})
	t.Run("browser_rpc", func(t *testing.T) {
		verifyBrowserRPC(t, admin, client, endpoint, key, secret, room)
	})
}

func requireUnauthenticated(t *testing.T, err error) {
	t.Helper()
	requireTwirpCode(t, err, twirp.Unauthenticated)
}

func requireTwirpCode(t *testing.T, err error, code twirp.ErrorCode) {
	t.Helper()
	var rejection twirp.Error
	if !errors.As(err, &rejection) || rejection.Code() != code {
		t.Fatalf("expected %s, got %v", code, err)
	}
}

func referencePeer(t *testing.T, endpoint, key, secret, room, identity string) *testclient.RTCClient {
	t.Helper()
	token, err := auth.NewAccessToken(key, secret).SetIdentity(identity).SetValidFor(time.Minute).
		SetVideoGrant(&auth.VideoGrant{RoomJoin: true, Room: room}).ToJWT()
	require.NoError(t, err)
	settings := &testclient.Options{
		AutoSubscribe:            true,
		RTCServicePath:           "/rtc/v1",
		UseJoinRequestQueryParam: true,
		SignalRequestInterceptor: func(message *livekit.SignalRequest, next testclient.SignalRequestHandler) error {
			if track := message.GetAddTrack(); track != nil {
				track.Source = livekit.TrackSource_MICROPHONE
			}
			return next(message)
		},
	}
	socket, err := testclient.NewWebSocketConn("ws"+strings.TrimPrefix(endpoint, "http"), token, settings)
	require.NoError(t, err)
	t.Cleanup(func() { _ = socket.Close() })
	peer, err := testclient.NewRTCClient(socket, true, settings)
	require.NoError(t, err)
	t.Cleanup(peer.Stop)
	go peer.Run()
	require.NoError(t, peer.WaitUntilConnected(6*time.Second))
	return peer
}

func requireQuietRTP(t *testing.T, peer *testclient.RTCClient) {
	t.Helper()
	last, since := peer.BytesReceived(), time.Now()
	require.Eventually(t, func() bool {
		if current := peer.BytesReceived(); current != last {
			last, since = current, time.Now()
		}
		return time.Since(since) >= 300*time.Millisecond
	}, 3*time.Second, 15*time.Millisecond)
}

func verifyCrossRoomGuards(t *testing.T, client livekit.RoomService, admin, sameRoomAdmin, crossRoomAdmin context.Context, room string) {
	t.Helper()
	operations := []struct {
		name string
		call func(context.Context, string) error
	}{
		{"forward", func(ctx context.Context, destination string) error {
			_, err := client.ForwardParticipant(ctx, &livekit.ForwardParticipantRequest{Room: room, Identity: "reference-publisher", DestinationRoom: destination})
			return err
		}},
		{"move", func(ctx context.Context, destination string) error {
			_, err := client.MoveParticipant(ctx, &livekit.MoveParticipantRequest{Room: room, Identity: "reference-publisher", DestinationRoom: destination})
			return err
		}},
	}
	for _, operation := range operations {
		t.Run(operation.name, func(t *testing.T) {
			requireUnauthenticated(t, operation.call(admin, "syncwave-r0-other"))
			requireTwirpCode(t, operation.call(sameRoomAdmin, room), twirp.InvalidArgument)
			err := operation.call(crossRoomAdmin, "syncwave-r0-other")
			requireTwirpCode(t, err, twirp.Unknown)
			require.ErrorContains(t, err, "not implemented")
		})
	}
}

func verifyBrowserRPC(t *testing.T, admin context.Context, client livekit.RoomService, endpoint, key, secret, room string) {
	t.Helper()
	const identity = "reference-browser-rpc"
	_, err := client.CreateRoom(admin, &livekit.CreateRoomRequest{Name: room, EmptyTimeout: 60})
	require.NoError(t, err)
	t.Cleanup(func() { _, _ = client.DeleteRoom(admin, &livekit.DeleteRoomRequest{Room: room}) })
	_, err = client.PerformRpc(admin, &livekit.PerformRpcRequest{Room: room, Method: "fixture.echo"})
	requireTwirpCode(t, err, twirp.InvalidArgument)
	_, err = client.PerformRpc(admin, &livekit.PerformRpcRequest{
		Room: room, DestinationIdentity: identity, Method: "fixture.echo", ResponseTimeoutMs: 250,
	})
	requireTwirpCode(t, err, twirp.Unavailable)
	require.ErrorContains(t, err, "no response from servers")

	fixture := os.Getenv("SYNCWAVE_RTC_R0_BROWSER_PROBE")
	require.NotEmpty(t, fixture)
	token, err := auth.NewAccessToken(key, secret).SetIdentity(identity).SetValidFor(time.Minute).
		SetVideoGrant(&auth.VideoGrant{RoomJoin: true, Room: room}).ToJWT()
	require.NoError(t, err)
	process := exec.Command("node", fixture)
	process.Env = append(process.Environ(), "SYNCWAVE_RTC_R0_BROWSER_URL=ws"+strings.TrimPrefix(endpoint, "http"),
		"SYNCWAVE_RTC_R0_BROWSER_TOKEN="+token)
	for i, setting := range process.Env {
		if strings.HasPrefix(strings.ToUpper(setting), "SYNCWAVE_RTC_R0_API_SECRET=") {
			process.Env[i] = "SYNCWAVE_RTC_R0_API_SECRET="
		}
	}
	process.Stderr = os.Stderr
	input, err := process.StdinPipe()
	require.NoError(t, err)
	output, err := process.StdoutPipe()
	require.NoError(t, err)
	require.NoError(t, process.Start())
	ready := make(chan string, 1)
	closed := make(chan error, 1)
	go func() {
		scan := bufio.NewScanner(output)
		for scan.Scan() {
			if strings.HasPrefix(scan.Text(), "R0_BROWSER_READY ") {
				ready <- scan.Text()
			}
		}
		close(ready)
		closed <- process.Wait()
	}()
	defer func() {
		_ = input.Close()
		select {
		case err := <-closed:
			require.NoError(t, err, "Chromium fixture cleanup")
		case <-time.After(5 * time.Second):
			_ = process.Process.Kill()
			t.Error("Chromium fixture cleanup timed out")
		}
	}()
	select {
	case version, ok := <-ready:
		require.True(t, ok, "Chromium exited before registering its RPC handler")
		t.Log(version)
	case <-time.After(15 * time.Second):
		t.Fatal("Chromium did not connect and register its RPC handler")
	}
	request := &livekit.PerformRpcRequest{
		Room: room, DestinationIdentity: identity, Method: "fixture.echo", Payload: "round trip", ResponseTimeoutMs: 1000,
	}
	response, err := client.PerformRpc(admin, request)
	require.NoError(t, err)
	require.Equal(t, "echo:round trip", response.GetPayload())
	request.Method = "fixture.missing"
	_, err = client.PerformRpc(admin, request)
	requireTwirpCode(t, err, twirp.InvalidArgument)
	require.ErrorContains(t, err, "RpcError 1400: Method not supported at destination")
	t.Log("reference_perform_rpc=browser_response,missing_identity_invalid_argument,missing_participant_unavailable,unsupported_method_1400")
}

func verifyConnectedRoom(t *testing.T, admin context.Context, client livekit.RoomService, endpoint, key, secret, room string) {
	t.Helper()
	require.NoError(t, prometheus.Init("rtc-r0-reference-client", livekit.NodeType_SERVER))
	const publisherID, subscriberID = "reference-publisher", "reference-subscriber"
	_, err := client.CreateRoom(admin, &livekit.CreateRoomRequest{Name: room, EmptyTimeout: 60})
	require.NoError(t, err)
	t.Cleanup(func() { _, _ = client.DeleteRoom(admin, &livekit.DeleteRoomRequest{Room: room}) })
	publisher := referencePeer(t, endpoint, key, secret, room, publisherID)
	subscriber := referencePeer(t, endpoint, key, secret, room, subscriberID)
	publication, err := publisher.AddStaticTrack("audio/opus", "reference-audio", "reference-audio")
	require.NoError(t, err)
	t.Cleanup(publication.Stop)
	require.Eventually(t, func() bool { return subscriber.BytesReceived() > 128 }, 5*time.Second, 20*time.Millisecond)

	current, err := client.ListParticipants(admin, &livekit.ListParticipantsRequest{Room: room})
	require.NoError(t, err)
	require.Len(t, current.GetParticipants(), 2)
	identity := &livekit.RoomParticipantIdentity{Room: room, Identity: publisherID}
	participant, err := client.GetParticipant(admin, identity)
	require.NoError(t, err)
	require.Equal(t, string(publisher.ID()), participant.GetSid())
	require.Len(t, participant.GetTracks(), 1)
	track := participant.GetTracks()[0]
	require.Equal(t, livekit.TrackSource_MICROPHONE, track.GetSource())
	t.Log("reference_list_get=two_connected_participants,live_opus")

	updated, err := client.UpdateParticipant(admin, &livekit.UpdateParticipantRequest{
		Room: room, Identity: publisherID, Name: "Fixture Publisher", Metadata: "participant reference",
		Attributes: map[string]string{"purpose": "fixture"},
	})
	require.NoError(t, err)
	require.Equal(t, "Fixture Publisher", updated.GetName())
	require.Equal(t, "participant reference", updated.GetMetadata())
	require.Equal(t, "fixture", updated.GetAttributes()["purpose"])
	require.Eventually(t, func() bool {
		return subscriber.GetRemoteParticipant(publisher.ID()).GetAttributes()["purpose"] == "fixture"
	}, 3*time.Second, 20*time.Millisecond)
	updatedRoom, err := client.UpdateRoomMetadata(admin, &livekit.UpdateRoomMetadataRequest{Room: room, Metadata: "room reference"})
	require.NoError(t, err)
	require.Equal(t, "room reference", updatedRoom.GetMetadata())
	listed, err := client.ListRooms(admin, &livekit.ListRoomsRequest{Names: []string{room}})
	require.NoError(t, err)
	require.Len(t, listed.GetRooms(), 1)
	require.Equal(t, updatedRoom.GetMetadata(), listed.GetRooms()[0].GetMetadata())
	t.Log("reference_metadata=participant_event,room_readback")

	received := make(chan string, 1)
	unintended := make(chan string, 1)
	for peer, messages := range map[*testclient.RTCClient]chan string{subscriber: received, publisher: unintended} {
		peer.SetOnDataReceived(func(data []byte, _ string) {
			select {
			case messages <- string(data):
			default:
			}
		})
	}
	_, err = client.SendData(admin, &livekit.SendDataRequest{
		Room: room, Data: []byte("targeted fixture"), Kind: livekit.DataPacket_RELIABLE,
		DestinationIdentities: []string{subscriberID},
	})
	require.NoError(t, err)
	select {
	case body := <-received:
		require.Equal(t, "targeted fixture", body)
	case <-time.After(3 * time.Second):
		t.Fatal("targeted data did not reach the subscriber")
	}
	select {
	case <-unintended:
		t.Fatal("targeted data reached the other participant")
	case <-time.After(300 * time.Millisecond):
	}
	t.Log("reference_send_data=targeted_reliable_delivery")

	subscription := &livekit.UpdateSubscriptionsRequest{Room: room, Identity: subscriberID, TrackSids: []string{track.GetSid()}}
	_, err = client.UpdateSubscriptions(admin, subscription)
	require.NoError(t, err)
	requireQuietRTP(t, subscriber)
	before := subscriber.BytesReceived()
	subscription.Subscribe = true
	_, err = client.UpdateSubscriptions(admin, subscription)
	require.NoError(t, err)
	require.Eventually(t, func() bool { return subscriber.BytesReceived() > before+128 }, 4*time.Second, 20*time.Millisecond)
	t.Log("reference_subscription=rtp_stops_and_resumes")

	mute := &livekit.MuteRoomTrackRequest{Room: room, Identity: publisherID, TrackSid: track.GetSid(), Muted: true}
	muted, err := client.MutePublishedTrack(admin, mute)
	require.NoError(t, err)
	require.Equal(t, track.GetSid(), muted.GetTrack().GetSid())
	require.True(t, muted.GetTrack().GetMuted())
	requireQuietRTP(t, subscriber)
	mute.Muted = false
	_, err = client.MutePublishedTrack(admin, mute)
	requireTwirpCode(t, err, twirp.FailedPrecondition)
	before = subscriber.BytesReceived()
	require.NoError(t, publisher.SendRequest(&livekit.SignalRequest{Message: &livekit.SignalRequest_Mute{
		Mute: &livekit.MuteTrackRequest{Sid: track.GetSid()},
	}}))
	require.Eventually(t, func() bool { return subscriber.BytesReceived() > before+128 }, 4*time.Second, 20*time.Millisecond)
	t.Log("reference_mute=rtp_stops,remote_unmute_denied,publisher_unmute_resumes")

	_, err = client.RemoveParticipant(admin, identity)
	require.NoError(t, err)
	requireQuietRTP(t, subscriber)
	current, err = client.ListParticipants(admin, &livekit.ListParticipantsRequest{Room: room})
	require.NoError(t, err)
	require.Len(t, current.GetParticipants(), 1)
	require.Equal(t, subscriberID, current.GetParticipants()[0].GetIdentity())
	_, err = client.GetParticipant(admin, identity)
	requireTwirpCode(t, err, twirp.NotFound)
	_, err = client.RemoveParticipant(admin, identity)
	requireTwirpCode(t, err, twirp.NotFound)
	t.Log("reference_remove=rtp_stops,removed_from_list,repeat_not_found")
}
