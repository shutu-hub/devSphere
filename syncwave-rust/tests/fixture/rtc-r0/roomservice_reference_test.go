package rtcr0

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"os/exec"
	"sort"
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
		t.Run(entry.encoding, func(t *testing.T) {
			verifyRustRoomServiceReads(t, httpClient, entry.client, entry.encoding)
		})
	}
}

func verifyRustRoomServiceReads(t *testing.T, httpClient *http.Client, client livekit.RoomService, encoding string) {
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
	if strings.HasPrefix(phase, "participant-update-") {
		if t.Name() != "TestRustRoomServiceReads/"+os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_PARTICIPANT_UPDATE") {
			return
		}
		require.Len(t, participants.Participants, 2)
		verifyRustParticipantUpdate(t, client, admin, other, media, lister, lookup, phase)
		return
	}
	if phase == "admin-remove" {
		encoding := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_REMOVE")
		if t.Name() != "TestRustRoomServiceReads/"+encoding {
			return
		}
		require.Len(t, participants.Participants, 2)
		for _, denied := range []context.Context{other, media, lister} {
			_, err := client.RemoveParticipant(denied, lookup)
			requireUnauthenticated(t, err)
		}
		_, err = client.RemoveParticipant(admin, &livekit.RoomParticipantIdentity{
			Room: room, Identity: identity, RevokeTokenTs: time.Now().Unix() + 120,
		})
		requireTwirpCode(t, err, twirp.InvalidArgument)
		read, err := client.ListParticipants(admin, listReq)
		require.NoError(t, err)
		require.Len(t, read.Participants, 2)
		cutoff := int64(0)
		if encoding == "json" {
			cutoff = time.Now().Unix() + 2
		}
		_, err = client.RemoveParticipant(admin, &livekit.RoomParticipantIdentity{
			Room: room, Identity: identity, RevokeTokenTs: cutoff,
		})
		require.NoError(t, err)
		read, err = client.ListParticipants(admin, listReq)
		require.NoError(t, err)
		require.Len(t, read.Participants, 1)
		require.NotEqual(t, identity, read.Participants[0].Identity)
		_, err = client.RemoveParticipant(admin, lookup)
		requireTwirpCode(t, err, twirp.NotFound)
		_, err = client.RemoveParticipant(admin, &livekit.RoomParticipantIdentity{
			Room: room, Identity: identity, RevokeTokenTs: time.Now().Unix() - 20,
		})
		require.NoError(t, err)
		t.Logf("Twirp removed the current media member, explicit=%t and absent repeat verified", cutoff != 0)
		return
	}
	if strings.HasPrefix(phase, "metadata-") {
		require.Len(t, participants.Participants, 2)
		if t.Name() != "TestRustRoomServiceReads/"+os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_METADATA") {
			return
		}
		const metadata = "Syncwave RTC fixture metadata"
		request := &livekit.UpdateRoomMetadataRequest{Room: room}
		if phase == "metadata-set" {
			request.Metadata = metadata
			for _, denied := range []context.Context{other, media, lister} {
				_, err := client.UpdateRoomMetadata(denied, request)
				requireUnauthenticated(t, err)
			}
			missing := room + "_missing"
			_, err := client.UpdateRoomMetadata(
				withGrant(&auth.VideoGrant{RoomAdmin: true, Room: missing}),
				&livekit.UpdateRoomMetadataRequest{Room: missing, Metadata: metadata},
			)
			requireTwirpCode(t, err, twirp.NotFound)
			checkMetadataHTTP(t, httpClient, admin, os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE"),
				strings.NewReader(strings.Repeat("x", 64*1024+1)), http.StatusRequestEntityTooLarge)
			checkMetadataHTTP(t, httpClient, admin, public, http.NoBody, http.StatusNotFound)
		} else {
			require.Equal(t, "metadata-clear", phase)
		}
		read, err := client.ListRooms(lister, &livekit.ListRoomsRequest{Names: []string{room}})
		require.NoError(t, err)
		require.Len(t, read.Rooms, 1)
		require.NotEqual(t, request.Metadata, read.Rooms[0].Metadata)
		for repeat := 0; repeat < 2; repeat++ {
			updated, err := client.UpdateRoomMetadata(admin, request)
			require.NoError(t, err)
			require.Equal(t, read.Rooms[0].Sid, updated.Sid)
			require.Equal(t, room, updated.Name)
			require.Equal(t, request.Metadata, updated.Metadata)
			require.Equal(t, read.Rooms[0].NumParticipants, updated.NumParticipants)
		}
		listed, err := client.ListRooms(lister, &livekit.ListRoomsRequest{Names: []string{room}})
		require.NoError(t, err)
		require.Len(t, listed.Rooms, 1)
		require.Equal(t, request.Metadata, listed.Rooms[0].Metadata)
		t.Logf("official Twirp verified %s, repeated write, room view and scope", phase)
		return
	}
	if strings.HasPrefix(phase, "subscriptions-") {
		if t.Name() == "TestRustRoomServiceReads/"+os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_SUBSCRIPTIONS") {
			verifyRustRoomServiceSubscriptions(t, client, admin, other, media, participants.Participants, lookup, phase)
		}
		return
	}
	if phase == "revoked" {
		require.Len(t, participants.Participants, 1)
		require.NotEqual(t, identity, participants.Participants[0].Identity)
		_, err = client.GetParticipant(admin, lookup)
		requireTwirpCode(t, err, twirp.NotFound)
		t.Log("RoomService independently observed authoritative seat removal")
		return
	}
	require.Contains(t, []string{"connected", "restored"}, phase)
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
	if encoding := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_MUTE"); encoding != "" {
		if phase == "restored" {
			for _, track := range member.Tracks {
				if track.Source == livekit.TrackSource_MICROPHONE {
					require.False(t, track.Muted)
					t.Log("the publisher restored the original microphone")
					return
				}
			}
			t.Fatal("missing restored microphone")
		}
		if t.Name() == "TestRustRoomServiceReads/"+encoding {
			verifyRustRoomServiceMute(t, client, admin, other, media, member, room)
		}
	}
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
	if goPublic := os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_GO_PUBLIC"); phase == "connected" && goPublic != "" {
		destination := room + "_unrelated"
		fullAdmin := withGrant(&auth.VideoGrant{
			RoomAdmin: true, RoomList: true, RoomCreate: true, Room: room, DestinationRoom: destination,
		})
		verifyRoomServiceBoundary(t, encoding, client, admin, lister, media, fullAdmin,
			os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE"), public, goPublic, room, identity, member.Tracks[0].Sid, destination)
	}
	t.Log("Official Twirp client verified local room and participants, live tracks and scope isolation")
}

type roomStatusRecorder struct {
	status int
}

func (recorder *roomStatusRecorder) RoundTrip(request *http.Request) (*http.Response, error) {
	response, err := http.DefaultTransport.RoundTrip(request)
	if err == nil {
		recorder.status = response.StatusCode
	}
	return response, err
}

func verifyRoomServiceBoundary(t *testing.T, encoding string, private livekit.RoomService,
	admin, lister, media, fullAdmin context.Context, privateURL, rustPublic, goPublic, room, target, trackID, destination string,
) {
	t.Helper()
	recorder := &roomStatusRecorder{}
	httpClient := &http.Client{Transport: recorder, Timeout: 4 * time.Second}
	clientFor := func(endpoint string) livekit.RoomService {
		if encoding == "protobuf" {
			return livekit.NewRoomServiceProtobufClient(endpoint, httpClient)
		}
		return livekit.NewRoomServiceJSONClient(endpoint, httpClient)
	}
	reject := func(listener, grant string, method roomServiceCall, ctx context.Context, status int, code twirp.ErrorCode) {
		recorder.status = 0
		err := method.call(ctx)
		requireTwirpCode(t, err, code)
		require.Equal(t, status, recorder.status, "%s/%s/%s", listener, grant, method.name)
		t.Logf("ROOM_SERVICE_BOUNDARY encoding=%s listener=%s grant=%s method=%s status=%d code=%s",
			encoding, listener, grant, method.name, recorder.status, code)
	}
	roomRequest := &livekit.ListRoomsRequest{Names: []string{room}}
	participantRequest := &livekit.ListParticipantsRequest{Room: room}
	snapshot := func() map[string][]string {
		rooms, err := private.ListRooms(lister, roomRequest)
		require.NoError(t, err)
		require.Len(t, rooms.Rooms, 1)
		members, err := private.ListParticipants(admin, participantRequest)
		require.NoError(t, err)
		require.Len(t, members.Participants, 2)
		result := map[string][]string{
			"room": {rooms.Rooms[0].Sid, rooms.Rooms[0].Name, rooms.Rooms[0].Metadata},
		}
		for _, member := range members.Participants {
			require.Equal(t, livekit.ParticipantInfo_ACTIVE, member.State)
			tracks := make([]string, 0, len(member.Tracks))
			for _, track := range member.Tracks {
				tracks = append(tracks, track.Sid)
			}
			sort.Strings(tracks)
			result[member.Identity] = append([]string{member.Sid, member.Metadata}, tracks...)
		}
		return result
	}
	before := snapshot()
	for _, listener := range []struct{ name, url string }{{"rust-public", rustPublic}, {"go-public", goPublic}} {
		for _, method := range roomServiceCalls(clientFor(listener.url), room, target, trackID, destination) {
			reject(listener.name, "media", method, media, http.StatusNotFound, twirp.BadRoute)
			reject(listener.name, "lab-admin", method, fullAdmin, http.StatusNotFound, twirp.BadRoute)
		}
	}
	unsupported := map[string]bool{
		"CreateRoom": true, "DeleteRoom": true, "SendData": true,
		"PerformRpc": true, "ForwardParticipant": true, "MoveParticipant": true,
	}
	for _, method := range roomServiceCalls(clientFor(privateURL), room, target, trackID, destination) {
		if unsupported[method.name] {
			reject("rust-private", "lab-admin", method, fullAdmin, http.StatusNotFound, twirp.BadRoute)
			reject("rust-private", "media", method, media, http.StatusNotFound, twirp.BadRoute)
		} else {
			reject("rust-private", "media", method, media, http.StatusUnauthorized, twirp.Unauthenticated)
		}
	}
	require.Equal(t, before, snapshot(), "the actual room, participants and tracks must survive denied operations")
}

func verifyRustParticipantUpdate(t *testing.T, client livekit.RoomService, admin, other, media, lister context.Context,
	lookup *livekit.RoomParticipantIdentity, phase string) {
	t.Helper()
	const name = "Syncwave fixture participant"
	const metadata = "Syncwave managed participant"
	request := &livekit.UpdateParticipantRequest{Room: lookup.Room, Identity: lookup.Identity}
	initial, err := client.GetParticipant(admin, lookup)
	require.NoError(t, err)
	switch phase {
	case "participant-update-restrict":
		require.True(t, initial.Permission.CanPublish)
		require.True(t, initial.Permission.CanSubscribe)
		require.NotEmpty(t, initial.Tracks)
		for _, denied := range []context.Context{other, media, lister} {
			_, err := client.UpdateParticipant(denied, request)
			requireUnauthenticated(t, err)
		}
		_, err := client.UpdateParticipant(admin, &livekit.UpdateParticipantRequest{Room: lookup.Room, Identity: "missing"})
		requireTwirpCode(t, err, twirp.NotFound)
		request.Name = strings.Repeat("x", 257)
		_, err = client.UpdateParticipant(admin, request)
		requireTwirpCode(t, err, twirp.InvalidArgument)
		request.Name = ""
		request.Attributes = map[string]string{"lk.test": strings.Repeat("x", 2048)}
		_, err = client.UpdateParticipant(admin, request)
		requireTwirpCode(t, err, twirp.InvalidArgument)
		request.Attributes = nil
		request.Permission = &livekit.ParticipantPermission{CanPublishData: true}
		_, err = client.UpdateParticipant(admin, request)
		requireTwirpCode(t, err, twirp.PermissionDenied)
		request.Permission = &livekit.ParticipantPermission{CanPublish: true, CanPublishSources: []livekit.TrackSource{livekit.TrackSource_SCREEN_SHARE_AUDIO}}
		_, err = client.UpdateParticipant(admin, request)
		requireTwirpCode(t, err, twirp.PermissionDenied)
		request.Name = name
		request.Metadata = metadata
		request.Attributes = map[string]string{"fixture-role": "restricted", "fixture-retained": "true"}
		request.Permission = &livekit.ParticipantPermission{}
	case "participant-update-restore":
		require.False(t, initial.Permission.CanSubscribe)
		require.False(t, initial.Permission.CanPublish)
		request.Attributes = map[string]string{"fixture-role": ""}
		request.Permission = &livekit.ParticipantPermission{CanPublish: true, CanSubscribe: true}
	default:
		t.Fatalf("unexpected participant update phase %s", phase)
	}
	result, err := client.UpdateParticipant(admin, request)
	require.NoError(t, err)
	require.Equal(t, initial.Sid, result.Sid)
	require.Greater(t, result.Version, initial.Version)
	require.Equal(t, name, result.Name)
	require.Equal(t, metadata, result.Metadata)
	require.Equal(t, "true", result.Attributes["fixture-retained"])
	if phase == "participant-update-restrict" {
		require.Equal(t, "restricted", result.Attributes["fixture-role"])
		require.False(t, result.Permission.CanPublish)
		require.False(t, result.Permission.CanSubscribe)
		require.Empty(t, result.Tracks)
	} else {
		require.NotContains(t, result.Attributes, "fixture-role")
		require.True(t, result.Permission.CanPublish)
		require.True(t, result.Permission.CanSubscribe)
		var sources []string
		require.NoError(t, json.Unmarshal([]byte(os.Getenv("SYNCWAVE_RTC_TEST_ROOM_SERVICE_MEDIA_SOURCES")), &sources))
		want := make([]livekit.TrackSource, 0, len(sources))
		for _, source := range sources {
			value, ok := livekit.TrackSource_value[strings.ToUpper(source)]
			require.True(t, ok)
			want = append(want, livekit.TrackSource(value))
		}
		require.Equal(t, want, result.Permission.CanPublishSources)
	}
	repeated, err := client.UpdateParticipant(admin, request)
	require.NoError(t, err)
	require.Equal(t, result.Version, repeated.Version)
	current, err := client.GetParticipant(admin, lookup)
	require.NoError(t, err)
	require.Equal(t, repeated.Version, current.Version)
	require.Equal(t, repeated.Permission.CanSubscribe, current.Permission.CanSubscribe)
	t.Logf("Twirp verified %s within the signed media ceiling and identical repeat", phase)
}

func checkMetadataHTTP(t *testing.T, httpClient *http.Client, admin context.Context, endpoint string, body io.Reader, status int) {
	t.Helper()
	request, err := http.NewRequestWithContext(admin, http.MethodPost, endpoint+"/twirp/livekit.RoomService/UpdateRoomMetadata", body)
	require.NoError(t, err)
	headers, ok := twirp.HTTPRequestHeaders(admin)
	require.True(t, ok)
	request.Header = headers.Clone()
	request.Header.Set("Content-Type", "application/json")
	response, err := httpClient.Do(request)
	require.NoError(t, err)
	defer response.Body.Close()
	require.Equal(t, status, response.StatusCode)
}

func verifyRustRoomServiceSubscriptions(t *testing.T, client livekit.RoomService, admin, other, media context.Context, participants []*livekit.ParticipantInfo, target *livekit.RoomParticipantIdentity, phase string) {
	t.Helper()
	require.Len(t, participants, 2)
	var microphone, publisherSID string
	for _, participant := range participants {
		if participant.Identity != target.Identity {
			for _, track := range participant.Tracks {
				if track.Source == livekit.TrackSource_MICROPHONE {
					microphone, publisherSID = track.Sid, participant.Sid
					break
				}
			}
		}
	}
	require.NotEmpty(t, microphone)
	request := &livekit.UpdateSubscriptionsRequest{Room: target.Room, Identity: target.Identity}
	switch phase {
	case "subscriptions-off":
		request.TrackSids = []string{microphone}
		for _, denied := range []context.Context{other, media} {
			_, err := client.UpdateSubscriptions(denied, request)
			requireUnauthenticated(t, err)
		}
		_, err := client.UpdateSubscriptions(admin, &livekit.UpdateSubscriptionsRequest{Room: target.Room, Identity: "missing", TrackSids: []string{microphone}})
		requireTwirpCode(t, err, twirp.NotFound)
	case "subscriptions-on":
		request.Subscribe = true
		request.ParticipantTracks = []*livekit.ParticipantTracks{{ParticipantSid: publisherSID, TrackSids: []string{microphone}}}
	default:
		t.Fatal("invalid subscription probe phase")
	}
	for range 2 {
		_, err := client.UpdateSubscriptions(admin, request)
		require.NoError(t, err)
	}
	t.Logf("RoomService applied %s twice for the current receiver", phase)
}

func verifyRustRoomServiceMute(t *testing.T, client livekit.RoomService, admin, other, media context.Context, member *livekit.ParticipantInfo, room string) {
	t.Helper()
	var microphone *livekit.TrackInfo
	for _, track := range member.Tracks {
		if track.Source == livekit.TrackSource_MICROPHONE {
			microphone = track
			break
		}
	}
	require.NotNil(t, microphone)
	require.False(t, microphone.Muted)
	request := &livekit.MuteRoomTrackRequest{Room: room, Identity: member.Identity, TrackSid: microphone.Sid, Muted: true}
	for _, denied := range []context.Context{other, media} {
		_, err := client.MutePublishedTrack(denied, request)
		requireUnauthenticated(t, err)
	}
	_, err := client.MutePublishedTrack(admin, &livekit.MuteRoomTrackRequest{Room: room, Identity: member.Identity, TrackSid: "TR_missing", Muted: true})
	requireTwirpCode(t, err, twirp.NotFound)
	for range 2 {
		response, err := client.MutePublishedTrack(admin, request)
		require.NoError(t, err)
		require.Equal(t, microphone.Sid, response.Track.Sid)
		require.True(t, response.Track.Muted)
	}
	current, err := client.GetParticipant(admin, &livekit.RoomParticipantIdentity{Room: room, Identity: member.Identity})
	require.NoError(t, err)
	require.Equal(t, member.Version+1, current.Version)
	_, err = client.MutePublishedTrack(admin, &livekit.MuteRoomTrackRequest{Room: room, Identity: member.Identity, TrackSid: microphone.Sid, Muted: false})
	requireTwirpCode(t, err, twirp.FailedPrecondition)
	t.Log("RoomService muted the current microphone once and rejected admin unmute")
}

type roomServiceCall struct {
	name string
	call func(context.Context) error
}

func roomServiceCalls(client livekit.RoomService, room, target, trackID, destination string) []roomServiceCall {
	participant := &livekit.RoomParticipantIdentity{Room: room, Identity: target}
	return []roomServiceCall{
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
			_, err := client.MutePublishedTrack(c, &livekit.MuteRoomTrackRequest{Room: room, Identity: target, TrackSid: trackID, Muted: true})
			return err
		}},
		{"UpdateParticipant", func(c context.Context) error {
			_, err := client.UpdateParticipant(c, &livekit.UpdateParticipantRequest{Room: room, Identity: target, Metadata: "reference"})
			return err
		}},
		{"UpdateSubscriptions", func(c context.Context) error {
			_, err := client.UpdateSubscriptions(c, &livekit.UpdateSubscriptionsRequest{Room: room, Identity: target, TrackSids: []string{trackID}, Subscribe: true})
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
			_, err := client.ForwardParticipant(c, &livekit.ForwardParticipantRequest{Room: room, Identity: target, DestinationRoom: destination})
			return err
		}},
		{"MoveParticipant", func(c context.Context) error {
			_, err := client.MoveParticipant(c, &livekit.MoveParticipantRequest{Room: room, Identity: target, DestinationRoom: destination})
			return err
		}},
		{"PerformRpc", func(c context.Context) error {
			_, err := client.PerformRpc(c, &livekit.PerformRpcRequest{Room: room, DestinationIdentity: target, Method: "reference", Payload: "reference"})
			return err
		}},
	}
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
	calls := roomServiceCalls(client, room, target, "TR_unconnected", "syncwave-r0-other")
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
