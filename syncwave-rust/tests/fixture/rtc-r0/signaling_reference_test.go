package rtcr0

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/base64"
	"encoding/json"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"strings"
	"testing"
	"time"

	"github.com/golang-jwt/jwt/v5"
	"github.com/gorilla/websocket"
	"github.com/livekit/protocol/auth"
	"github.com/livekit/protocol/livekit"
	"github.com/stretchr/testify/require"
	"github.com/twitchtv/twirp"
	"google.golang.org/protobuf/proto"
	"google.golang.org/protobuf/reflect/protoreflect"
)

type signalFixture struct {
	endpoint string
	key      string
	secret   string
}

func stockSignalFixture(t *testing.T) signalFixture {
	t.Helper()
	f := signalFixture{
		endpoint: os.Getenv("SYNCWAVE_RTC_R0_STOCK_URL"),
		key:      os.Getenv("SYNCWAVE_RTC_R0_API_KEY"),
		secret:   os.Getenv("SYNCWAVE_RTC_R0_API_SECRET"),
	}
	parsed, err := url.Parse(f.endpoint)
	require.NoError(t, err)
	require.Equal(t, "http", parsed.Scheme)
	require.Equal(t, "127.0.0.1", parsed.Hostname())
	require.NotEmpty(t, parsed.Port())
	require.NotEmpty(t, f.key)
	require.NotEmpty(t, f.secret)
	return f
}

func signalToken(t *testing.T, f signalFixture, room, identity string, join, updateOwnMetadata bool) string {
	t.Helper()
	token, err := auth.NewAccessToken(f.key, f.secret).SetIdentity(identity).SetValidFor(time.Minute).
		SetMetadata("token-metadata").SetAttributes(map[string]string{"retained": "token-value"}).
		SetVideoGrant(&auth.VideoGrant{Room: room, RoomJoin: join, CanUpdateOwnMetadata: &updateOwnMetadata}).ToJWT()
	require.NoError(t, err)
	return token
}

func signalWrap(t *testing.T, request *livekit.JoinRequest, compression livekit.WrappedJoinRequest_Compression) string {
	t.Helper()
	payload, err := proto.Marshal(request)
	require.NoError(t, err)
	if compression == livekit.WrappedJoinRequest_GZIP {
		var buffer bytes.Buffer
		writer := gzip.NewWriter(&buffer)
		_, err = writer.Write(payload)
		require.NoError(t, err)
		require.NoError(t, writer.Close())
		payload = buffer.Bytes()
	}
	return signalWrapBytes(t, payload, compression)
}

func signalWrapBytes(t *testing.T, payload []byte, compression livekit.WrappedJoinRequest_Compression) string {
	t.Helper()
	wrapped, err := proto.Marshal(&livekit.WrappedJoinRequest{Compression: compression, JoinRequest: payload})
	require.NoError(t, err)
	return base64.URLEncoding.EncodeToString(wrapped)
}

func signalURL(endpoint, path string, query url.Values) string {
	if len(query) == 0 {
		return endpoint + path
	}
	return endpoint + path + "?" + query.Encode()
}

func signalGet(t *testing.T, fixture signalFixture, path, token string, query url.Values) (int, string) {
	t.Helper()
	client := &http.Client{Timeout: 5 * time.Second}
	request, err := http.NewRequest(http.MethodGet, signalURL(fixture.endpoint, path, query), nil)
	require.NoError(t, err)
	if token != "" {
		request.Header.Set("Authorization", "Bearer "+token)
	}
	response, err := client.Do(request)
	require.NoError(t, err)
	defer response.Body.Close()
	body, err := io.ReadAll(io.LimitReader(response.Body, 4096))
	require.NoError(t, err)
	return response.StatusCode, strings.TrimSpace(string(body))
}

func signalDial(fixture signalFixture, path, token string, query url.Values) (*websocket.Conn, *http.Response, error) {
	uri := signalURL(strings.Replace(fixture.endpoint, "http://", "ws://", 1), path, query)
	header := http.Header{}
	if token != "" {
		header.Set("Authorization", "Bearer "+token)
	}
	return (&websocket.Dialer{HandshakeTimeout: 5 * time.Second}).Dial(uri, header)
}

func signalRead(t *testing.T, conn *websocket.Conn) *livekit.SignalResponse {
	t.Helper()
	require.NoError(t, conn.SetReadDeadline(time.Now().Add(5*time.Second)))
	messageType, body, err := conn.ReadMessage()
	require.NoError(t, err)
	require.Equal(t, websocket.BinaryMessage, messageType)
	var message livekit.SignalResponse
	require.NoError(t, proto.Unmarshal(body, &message))
	return &message
}

func TestStockSignalAdmissionReference(t *testing.T) {
	f := stockSignalFixture(t)
	room := "signal-validation-reference"
	valid := signalToken(t, f, room, "signal-admission", true, true)
	noJoin := signalToken(t, f, room, "signal-no-join", false, false)
	emptyIdentity := signalToken(t, f, room, "", true, false)
	emptyRoom := signalToken(t, f, "", "signal-no-room", true, false)
	noMetadata := signalToken(t, f, room, "signal-no-metadata", true, false)
	expired, err := jwt.NewWithClaims(jwt.SigningMethodHS256, jwt.MapClaims{
		"iss": f.key, "sub": "signal-expired", "nbf": time.Now().Add(-time.Hour).Unix(),
		"exp":   time.Now().Add(-5 * time.Minute).Unix(),
		"video": map[string]any{"roomJoin": true, "room": room},
	}).SignedString([]byte(f.secret))
	require.NoError(t, err)
	jr := &livekit.JoinRequest{ClientInfo: &livekit.ClientInfo{Protocol: 20}}
	v1 := url.Values{"join_request": {signalWrap(t, jr, livekit.WrappedJoinRequest_NONE)}}
	compressed := url.Values{"join_request": {signalWrap(t, jr, livekit.WrappedJoinRequest_GZIP)}}
	metadata := url.Values{"join_request": {signalWrap(t, &livekit.JoinRequest{Metadata: "fixture"}, livekit.WrappedJoinRequest_NONE)}}
	for _, entry := range []struct {
		name, path, token string
		query             url.Values
		status            int
		both              bool
	}{
		{"legacy-ok", "/rtc", valid, nil, 200, false},
		{"v1-none", "/rtc/v1", valid, v1, 200, false},
		{"v1-gzip", "/rtc/v1", valid, compressed, 200, false},
		{"legacy-missing-token", "/rtc", "", nil, 401, true},
		{"v1-missing-token", "/rtc/v1", "", v1, 401, true},
		{"legacy-no-join-grant", "/rtc", noJoin, nil, 401, true},
		{"v1-no-join-grant", "/rtc/v1", noJoin, v1, 401, true},
		{"legacy-empty-identity", "/rtc", emptyIdentity, nil, 400, true},
		{"v1-empty-identity", "/rtc/v1", emptyIdentity, v1, 400, true},
		{"legacy-empty-signed-room", "/rtc", emptyRoom, url.Values{"room": {room}}, 400, true},
		{"v1-empty-signed-room", "/rtc/v1", emptyRoom, v1, 400, true},
		{"legacy-expired", "/rtc", expired, nil, 401, true},
		{"v1-expired", "/rtc/v1", expired, v1, 401, true},
		{"legacy-removed-publish", "/rtc", valid, url.Values{"publish": {"suffix"}}, 400, true},
		{"legacy-attribute-base64", "/rtc", valid, url.Values{"attributes": {"invalid!"}}, 400, false},
		{"v1-missing-envelope", "/rtc/v1", valid, nil, 400, true},
		{"v1-invalid-envelope-base64", "/rtc/v1", valid, url.Values{"join_request": {"invalid!"}}, 400, true},
		{"v1-invalid-envelope-proto", "/rtc/v1", valid, url.Values{"join_request": {base64.URLEncoding.EncodeToString([]byte{0x0a})}}, 400, true},
		{"v1-invalid-inner-proto", "/rtc/v1", valid, url.Values{"join_request": {signalWrapBytes(t, []byte{0x0a}, livekit.WrappedJoinRequest_NONE)}}, 400, true},
		{"v1-invalid-gzip", "/rtc/v1", valid, url.Values{"join_request": {signalWrapBytes(t, []byte("fixture"), livekit.WrappedJoinRequest_GZIP)}}, 400, true},
		{"v1-metadata-permission", "/rtc/v1", noMetadata, metadata, 401, true},
	} {
		t.Run(entry.name, func(t *testing.T) {
			status, body := signalGet(t, f, entry.path+"/validate", entry.token, entry.query)
			require.Equal(t, entry.status, status)
			if status == 200 {
				require.Equal(t, "success", body)
			}
			if entry.both {
				conn, response, err := signalDial(f, entry.path, entry.token, entry.query)
				if conn != nil {
					conn.Close()
				}
				require.Error(t, err)
				require.NotNil(t, response)
				response.Body.Close()
				require.Equal(t, entry.status, response.StatusCode)
			}
			t.Logf("case=%s validation=%d matching_upgrade=%t", entry.name, status, entry.both)
		})
	}
	for _, path := range []string{"/rtc", "/rtc/v1"} {
		status, _ := signalGet(t, f, path, valid, v1)
		require.Equal(t, 404, status)
	}
	token, err := auth.NewAccessToken(f.key, f.secret).SetIdentity("signal-validation-observer").
		SetVideoGrant(&auth.VideoGrant{RoomList: true}).SetValidFor(time.Minute).ToJWT()
	require.NoError(t, err)
	admin, err := twirp.WithHTTPRequestHeaders(context.Background(), http.Header{"Authorization": {"Bearer " + token}})
	require.NoError(t, err)
	service := livekit.NewRoomServiceJSONClient(f.endpoint, &http.Client{Timeout: 5 * time.Second})
	listed, err := service.ListRooms(admin, &livekit.ListRoomsRequest{Names: []string{room}})
	require.NoError(t, err)
	require.Empty(t, listed.GetRooms(), "validation and rejected upgrades must leave no room")
}

func TestStockSignalFirstJoinAndHeartbeatReference(t *testing.T) {
	f := stockSignalFixture(t)
	for _, entry := range []struct {
		name, path  string
		compression livekit.WrappedJoinRequest_Compression
	}{
		{"legacy", "/rtc", 0},
		{"v1-none", "/rtc/v1", livekit.WrappedJoinRequest_NONE},
		{"v1-gzip", "/rtc/v1", livekit.WrappedJoinRequest_GZIP},
	} {
		t.Run(entry.name, func(t *testing.T) {
			room, identity := "signal-"+entry.name, "signal-fixture-"+entry.name
			token := signalToken(t, f, room, identity, true, true)
			query := url.Values{"protocol": {"20"}, "auto_subscribe": {"1"}, "room": {"different-untrusted-query"}}
			if entry.path == "/rtc/v1" {
				query.Set("join_request", signalWrap(t, &livekit.JoinRequest{
					ClientInfo:            &livekit.ClientInfo{Protocol: 20},
					ConnectionSettings:    &livekit.ConnectionSettings{AutoSubscribe: true},
					Metadata:              "request-metadata",
					ParticipantAttributes: map[string]string{"retained": "", "added": "request-value"},
				}, entry.compression))
			} else {
				query.Set("attributes", "invalid!")
			}
			conn, response, err := signalDial(f, entry.path, token, query)
			require.NoError(t, err)
			defer conn.Close()
			require.Equal(t, 101, response.StatusCode)
			message := signalRead(t, conn)
			join := message.GetJoin()
			require.NotNil(t, join, "first message type %T", message.Message)
			require.Equal(t, room, join.GetRoom().GetName())
			require.Equal(t, identity, join.GetParticipant().GetIdentity())
			require.NotEmpty(t, join.GetParticipant().GetSid())
			require.Equal(t, "token-value", join.GetParticipant().GetAttributes()["retained"])
			if entry.path == "/rtc/v1" {
				require.Equal(t, "request-metadata", join.GetParticipant().GetMetadata())
				require.Equal(t, "request-value", join.GetParticipant().GetAttributes()["added"])
			} else {
				require.Equal(t, "token-metadata", join.GetParticipant().GetMetadata())
			}
			now := time.Now().UnixMilli()
			ping, err := proto.Marshal(&livekit.SignalRequest{Message: &livekit.SignalRequest_PingReq{PingReq: &livekit.Ping{Timestamp: now}}})
			require.NoError(t, err)
			require.NoError(t, conn.WriteMessage(websocket.BinaryMessage, ping))
			var pong *livekit.Pong
			for attempts := 0; attempts < 8 && pong == nil; attempts++ {
				pong = signalRead(t, conn).GetPongResp()
			}
			require.NotNil(t, pong)
			require.Equal(t, now, pong.LastPingTimestamp)
			require.GreaterOrEqual(t, pong.Timestamp, now)
			legacy, err := proto.Marshal(&livekit.SignalRequest{Message: &livekit.SignalRequest_Ping{Ping: now}})
			require.NoError(t, err)
			require.NoError(t, conn.WriteMessage(websocket.BinaryMessage, legacy))
			var legacyPong int64
			for attempts := 0; attempts < 8 && legacyPong == 0; attempts++ {
				legacyPong = signalRead(t, conn).GetPong()
			}
			require.GreaterOrEqual(t, legacyPong, now)
			t.Log("upgrade=101 join_before_pong=true signed_room_selected=true matching_ping=true legacy_pong=true")
		})
	}
}

func TestStockResumeWithoutParticipantReference(t *testing.T) {
	f := stockSignalFixture(t)
	for _, path := range []string{"/rtc", "/rtc/v1"} {
		t.Run(path, func(t *testing.T) {
			token := signalToken(t, f, "signal-resume-absent", "signal-missing", true, false)
			query := url.Values{"protocol": {"20"}, "reconnect": {"1"}, "sid": {"PA_missing"}}
			if path == "/rtc/v1" {
				query.Set("join_request", signalWrap(t, &livekit.JoinRequest{
					ClientInfo:     &livekit.ClientInfo{Protocol: 20},
					Reconnect:      true,
					ParticipantSid: "PA_missing",
				}, livekit.WrappedJoinRequest_NONE))
			}
			conn, response, err := signalDial(f, path, token, query)
			require.NoError(t, err)
			defer conn.Close()
			require.Equal(t, 101, response.StatusCode)
			message := signalRead(t, conn)
			leave := message.GetLeave()
			require.NotNil(t, leave, "first resume frame type %T", message.Message)
			require.Equal(t, livekit.DisconnectReason_STATE_MISMATCH, leave.GetReason())
			require.Equal(t, livekit.LeaveRequest_RECONNECT, leave.GetAction())
			t.Log("upgrade=101 initial_resume=leave reason=STATE_MISMATCH action=RECONNECT")
		})
	}
}

func TestStockBrowserSignalRecoveryReference(t *testing.T) {
	f := stockSignalFixture(t)
	const room = "signal-browser-recovery"
	publisher := signalToken(t, f, room, "signal-browser-publisher", true, true)
	subscriber := signalToken(t, f, room, "signal-browser-subscriber", true, true)
	admin, err := auth.NewAccessToken(f.key, f.secret).SetIdentity("signal-browser-admin").
		SetVideoGrant(&auth.VideoGrant{RoomAdmin: true, Room: room}).SetValidFor(time.Minute).ToJWT()
	require.NoError(t, err)
	script := os.Getenv("SYNCWAVE_RTC_R0_BROWSER_PROBE")
	require.NotEmpty(t, script)
	ctx, cancel := context.WithTimeout(context.Background(), 49*time.Second)
	defer cancel()
	command := exec.CommandContext(ctx, "node", script)
	command.Env = append(os.Environ(),
		"SYNCWAVE_RTC_R0_BROWSER_URL="+strings.Replace(f.endpoint, "http:", "ws:", 1),
		"SYNCWAVE_RTC_R0_SIGNAL_ROOM="+room,
		"SYNCWAVE_RTC_R0_SIGNAL_PUBLISHER="+publisher,
		"SYNCWAVE_RTC_R0_SIGNAL_SUBSCRIBER="+subscriber,
		"SYNCWAVE_RTC_R0_SIGNAL_ADMIN="+admin,
	)
	output, err := command.CombinedOutput()
	t.Log(strings.TrimSpace(string(output)))
	require.NoError(t, err)
	require.Contains(t, string(output), "R0_SIGNAL_SDK_RESUME")
	require.Contains(t, string(output), "R0_SIGNAL_SDK_FULL_RECONNECT")
}

type wireField struct {
	Name     string `json:"name"`
	Number   int32  `json:"number"`
	Kind     string `json:"kind"`
	Cardinal string `json:"cardinality"`
	Type     string `json:"type,omitempty"`
	Oneof    string `json:"oneof,omitempty"`
	Presence bool   `json:"presence"`
	Map      bool   `json:"map,omitempty"`
}

type wireMethod struct {
	Path     string `json:"path"`
	Request  string `json:"request"`
	Response string `json:"response"`
}

func TestStockSignalWireCatalog(t *testing.T) {
	roots := []proto.Message{
		&livekit.SignalRequest{}, &livekit.SignalResponse{},
		&livekit.WrappedJoinRequest{}, &livekit.JoinRequest{},
	}
	pinned := []struct {
		message proto.Message
		field   protoreflect.Name
		number  protoreflect.FieldNumber
	}{
		{&livekit.SignalRequest{}, "sync_state", 12},
		{&livekit.SignalRequest{}, "ping_req", 16},
		{&livekit.SignalResponse{}, "join", 1},
		{&livekit.SignalResponse{}, "leave", 8},
		{&livekit.SignalResponse{}, "reconnect", 19},
		{&livekit.SignalResponse{}, "pong_resp", 20},
		{&livekit.WrappedJoinRequest{}, "join_request", 2},
		{&livekit.JoinRequest{}, "last_pong_timestamp", 11},
	}
	for _, anchor := range pinned {
		field := anchor.message.ProtoReflect().Descriptor().Fields().ByName(anchor.field)
		require.NotNil(t, field)
		require.Equal(t, anchor.number, field.Number(), "%s", field.FullName())
	}

	catalog := struct {
		Roots    []string                    `json:"roots"`
		Messages map[string][]wireField      `json:"messages"`
		Enums    map[string]map[string]int32 `json:"enums"`
		Methods  []wireMethod                `json:"roomservice_methods"`
	}{
		Messages: map[string][]wireField{},
		Enums:    map[string]map[string]int32{},
	}
	var visit func(protoreflect.MessageDescriptor)
	visit = func(message protoreflect.MessageDescriptor) {
		name := string(message.FullName())
		if _, seen := catalog.Messages[name]; seen {
			return
		}
		fields := message.Fields()
		catalog.Messages[name] = make([]wireField, 0, fields.Len())
		for i := 0; i < fields.Len(); i++ {
			field := fields.Get(i)
			entry := wireField{
				Name: string(field.Name()), Number: int32(field.Number()), Kind: field.Kind().String(),
				Cardinal: field.Cardinality().String(), Presence: field.HasPresence(), Map: field.IsMap(),
			}
			if oneof := field.ContainingOneof(); oneof != nil {
				entry.Oneof = string(oneof.Name())
			}
			if nested := field.Message(); nested != nil {
				entry.Type = string(nested.FullName())
				visit(nested)
			}
			if enum := field.Enum(); enum != nil {
				entry.Type = string(enum.FullName())
				if _, seen := catalog.Enums[entry.Type]; !seen {
					values := enum.Values()
					catalog.Enums[entry.Type] = make(map[string]int32, values.Len())
					for j := 0; j < values.Len(); j++ {
						value := values.Get(j)
						catalog.Enums[entry.Type][string(value.Name())] = int32(value.Number())
					}
				}
			}
			catalog.Messages[name] = append(catalog.Messages[name], entry)
		}
	}
	for _, root := range roots {
		descriptor := root.ProtoReflect().Descriptor()
		catalog.Roots = append(catalog.Roots, string(descriptor.FullName()))
		visit(descriptor)
	}
	roomService := livekit.File_livekit_room_proto.Services().ByName("RoomService")
	require.NotNil(t, roomService)
	methods := roomService.Methods()
	require.Equal(t, 14, methods.Len())
	for i := 0; i < methods.Len(); i++ {
		method := methods.Get(i)
		catalog.Methods = append(catalog.Methods, wireMethod{
			Path:    livekit.RoomServicePathPrefix + string(method.Name()),
			Request: string(method.Input().FullName()), Response: string(method.Output().FullName()),
		})
		visit(method.Input())
		visit(method.Output())
	}
	if output := os.Getenv("SYNCWAVE_RTC_R0_SIGNAL_SCHEMA"); output != "" {
		data, err := json.MarshalIndent(catalog, "", "  ")
		require.NoError(t, err)
		require.NoError(t, os.WriteFile(output, append(data, '\n'), 0600))
	}
	t.Logf("R0_SIGNAL_SCHEMA roots=%d messages=%d enums=%d fixed_tags=%d roomservice_methods=%d",
		len(catalog.Roots), len(catalog.Messages), len(catalog.Enums), len(pinned), len(catalog.Methods))
}
