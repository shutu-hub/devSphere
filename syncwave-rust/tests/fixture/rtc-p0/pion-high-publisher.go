// Native publisher for the isolated High level negotiation fixture.
package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"

	"github.com/gorilla/websocket"
	"github.com/livekit/protocol/livekit"
	"github.com/pion/interceptor"
	"github.com/pion/rtp"
	"github.com/pion/rtp/codecs"
	"github.com/pion/webrtc/v4"
	"github.com/pion/webrtc/v4/pkg/media"
	"google.golang.org/protobuf/proto"
)

type input struct {
	Endpoint string
	Root     string
	Token    string
	Profile  string
	Frames   [][]byte
}

func levels(sdp string) []string {
	var result []string
	for _, line := range strings.Split(sdp, "\n") {
		line = strings.TrimSpace(line)
		if strings.HasPrefix(line, "a=fmtp:") && strings.Contains(line, "profile-level-id=") {
			result = append(result, line)
		}
	}
	return result
}

func logJSON(label string, value any) {
	data, _ := json.Marshal(value)
	fmt.Printf("%s %s\n", label, data)
}

func openSignal(params input) (*websocket.Conn, error) {
	address, err := url.Parse(params.Endpoint)
	if err != nil || address.Scheme != "wss" || address.Hostname() != "turn.syncwave.test" || address.Port() == "" {
		return nil, errors.New("expected the isolated WSS fixture endpoint")
	}
	root, err := os.ReadFile(params.Root)
	if err != nil {
		return nil, err
	}
	trust := x509.NewCertPool()
	if !trust.AppendCertsFromPEM(root) {
		return nil, errors.New("fixture root was invalid")
	}
	join, err := proto.Marshal(&livekit.JoinRequest{
		ClientInfo:         &livekit.ClientInfo{Sdk: livekit.ClientInfo_GO, Protocol: 20},
		ConnectionSettings: &livekit.ConnectionSettings{AutoSubscribe: false},
	})
	if err != nil {
		return nil, err
	}
	wrapped, err := proto.Marshal(&livekit.WrappedJoinRequest{JoinRequest: join})
	if err != nil {
		return nil, err
	}
	address.Path = "/rtc/v1"
	address.RawQuery = url.Values{"join_request": {base64.URLEncoding.EncodeToString(wrapped)}}.Encode()
	dialer := websocket.Dialer{
		HandshakeTimeout: 5 * time.Second,
		TLSClientConfig:  &tls.Config{RootCAs: trust, MinVersion: tls.VersionTLS12},
		NetDialContext: func(ctx context.Context, network, _ string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, network, net.JoinHostPort("127.0.0.1", address.Port()))
		},
	}
	socket, response, err := dialer.Dial(address.String(), http.Header{"Authorization": {"Bearer " + params.Token}})
	if err != nil && response != nil {
		defer response.Body.Close()
		return nil, fmt.Errorf("WSS upgrade HTTP %d: %w", response.StatusCode, err)
	}
	return socket, err
}

func send(socket *websocket.Conn, request *livekit.SignalRequest) error {
	message, err := proto.Marshal(request)
	if err != nil {
		return err
	}
	return socket.WriteMessage(websocket.BinaryMessage, message)
}

func read(socket *websocket.Conn) (*livekit.SignalResponse, error) {
	_, message, err := socket.ReadMessage()
	if err != nil {
		return nil, err
	}
	var response livekit.SignalResponse
	if err = proto.Unmarshal(message, &response); err != nil {
		return nil, err
	}
	if leave := response.GetLeave(); leave != nil {
		return nil, fmt.Errorf("server leave: %s", leave.Reason)
	}
	return &response, nil
}

func run(params input) error {
	if len(params.Frames) == 0 || params.Token == "" {
		return errors.New("missing actual H.264 frames or authority grant")
	}
	if params.Profile != "64001f" && params.Profile != "640033" {
		return errors.New("unsupported High fixture level")
	}
	socket, err := openSignal(params)
	if err != nil {
		return err
	}
	defer socket.Close()
	if err := socket.SetReadDeadline(time.Now().Add(12 * time.Second)); err != nil {
		return err
	}
	for {
		response, err := read(socket)
		if err != nil {
			return fmt.Errorf("waiting for join: %w", err)
		}
		if response.GetJoin() != nil {
			break
		}
	}

	codec := webrtc.RTPCodecCapability{MimeType: webrtc.MimeTypeH264, ClockRate: 90000,
		SDPFmtpLine: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=" + params.Profile}
	var engine webrtc.MediaEngine
	if err := engine.RegisterCodec(webrtc.RTPCodecParameters{RTPCodecCapability: codec, PayloadType: 102}, webrtc.RTPCodecTypeVideo); err != nil {
		return err
	}
	var settings webrtc.SettingEngine
	settings.SetIncludeLoopbackCandidate(true)
	settings.SetIPFilter(func(ip net.IP) bool { return ip.IsLoopback() })
	settings.SetNetworkTypes([]webrtc.NetworkType{webrtc.NetworkTypeUDP4})
	registry := &interceptor.Registry{}
	if err := webrtc.RegisterDefaultInterceptors(&engine, registry); err != nil {
		return err
	}
	peer, err := webrtc.NewAPI(webrtc.WithMediaEngine(&engine), webrtc.WithSettingEngine(settings),
		webrtc.WithInterceptorRegistry(registry)).NewPeerConnection(webrtc.Configuration{})
	if err != nil {
		return err
	}
	defer peer.Close()
	connected := make(chan struct{}, 1)
	peer.OnConnectionStateChange(func(state webrtc.PeerConnectionState) {
		if state == webrtc.PeerConnectionStateConnected {
			select {
			case connected <- struct{}{}:
			default:
			}
		}
	})
	track, err := webrtc.NewTrackLocalStaticSample(codec, "high-camera", "pion-publisher", webrtc.WithPayloader(
		func(webrtc.RTPCodecCapability) (rtp.Payloader, error) {
			return &codecs.H264Payloader{DisableStapA: true}, nil
		}))
	if err != nil {
		return err
	}
	if _, err = peer.AddTransceiverFromTrack(track, webrtc.RTPTransceiverInit{Direction: webrtc.RTPTransceiverDirectionSendonly}); err != nil {
		return err
	}
	if err = send(socket, &livekit.SignalRequest{Message: &livekit.SignalRequest_AddTrack{AddTrack: &livekit.AddTrackRequest{
		Cid: track.ID(), Name: "High camera", Type: livekit.TrackType_VIDEO, Source: livekit.TrackSource_CAMERA, Width: 320, Height: 240,
	}}}); err != nil {
		return err
	}
	var trackSID string
	for trackSID == "" {
		response, err := read(socket)
		if err != nil {
			return fmt.Errorf("waiting for publication: %w", err)
		}
		if published := response.GetTrackPublished(); published != nil && published.Cid == track.ID() {
			trackSID = published.GetTrack().GetSid()
		}
	}
	offer, err := peer.CreateOffer(nil)
	if err != nil {
		return err
	}
	gathered := webrtc.GatheringCompletePromise(peer)
	if err = peer.SetLocalDescription(offer); err != nil {
		return err
	}
	select {
	case <-gathered:
	case <-time.After(3 * time.Second):
		return errors.New("ICE did not gather local fixture candidates")
	}
	sdp := peer.LocalDescription().SDP
	logJSON("PION_HIGH_OFFER", levels(sdp))
	if err = send(socket, &livekit.SignalRequest{Message: &livekit.SignalRequest_Offer{Offer: &livekit.SessionDescription{
		Type: "offer", Sdp: sdp, Id: 1,
	}}}); err != nil {
		return err
	}
	if err := socket.SetReadDeadline(time.Now().Add(60 * time.Second)); err != nil {
		return err
	}
	readError := make(chan error, 1)
	go func() {
		var waiting []webrtc.ICECandidateInit
		for {
			response, err := read(socket)
			if err != nil {
				readError <- err
				return
			}
			if answer := response.GetAnswer(); answer != nil {
				logJSON("PION_HIGH_ANSWER", levels(answer.Sdp))
				if err = peer.SetRemoteDescription(webrtc.SessionDescription{Type: webrtc.SDPTypeAnswer, SDP: answer.Sdp}); err != nil {
					readError <- fmt.Errorf("set publisher answer: %w", err)
					return
				}
				for _, candidate := range waiting {
					_ = peer.AddICECandidate(candidate)
				}
				waiting = nil
			} else if hint := response.GetTrickle(); hint != nil && hint.CandidateInit != "" {
				var candidate webrtc.ICECandidateInit
				if json.Unmarshal([]byte(hint.CandidateInit), &candidate) == nil {
					if peer.RemoteDescription() == nil {
						waiting = append(waiting, candidate)
					} else {
						_ = peer.AddICECandidate(candidate)
					}
				}
			}
		}
	}()
	select {
	case <-connected:
	case err := <-readError:
		return err
	case <-time.After(8 * time.Second):
		return errors.New("Pion media did not reach ICE/DTLS connected")
	}
	logJSON("PION_HIGH_READY", map[string]string{"track": trackSID})
	frames := time.NewTicker(time.Second / 15)
	defer frames.Stop()
	ping := time.NewTicker(3 * time.Second)
	defer ping.Stop()
	index := 0
	for {
		select {
		case <-frames.C:
			if err := track.WriteSample(media.Sample{Data: params.Frames[index%len(params.Frames)], Duration: time.Second / 15}); err != nil {
				return err
			}
			index++
			if index == 15 {
				var sent uint32
				for _, entry := range peer.GetStats() {
					if rtp, ok := entry.(webrtc.OutboundRTPStreamStats); ok {
						sent += rtp.PacketsSent
					}
				}
				logJSON("PION_HIGH_SENT", map[string]any{"samples": index, "packets": sent})
			}
		case <-ping.C:
			if err := send(socket, &livekit.SignalRequest{Message: &livekit.SignalRequest_PingReq{PingReq: &livekit.Ping{Timestamp: time.Now().UnixMilli()}}}); err != nil {
				return err
			}
		case err := <-readError:
			logJSON("PION_HIGH_CLOSED", map[string]any{"at": time.Now().UnixMilli(), "framesWritten": index})
			return err
		}
	}
}

func main() {
	var params input
	if err := json.NewDecoder(os.Stdin).Decode(&params); err != nil {
		fmt.Fprintln(os.Stderr, "invalid Pion fixture input")
		os.Exit(1)
	}
	if err := run(params); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
