// A Pion subscriber that sends FIR through its negotiated SRTCP transport.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"log"
	"net"
	"os"
	"sync"
	"time"

	"github.com/pion/interceptor"
	"github.com/pion/rtcp"
	"github.com/pion/rtp/codecs"
	"github.com/pion/webrtc/v4"
	"github.com/pion/webrtc/v4/pkg/media/samplebuilder"
)

type measurement struct {
	AudioSSRC   uint32 `json:"audioSsrc"`
	VideoSSRC   uint32 `json:"videoSsrc"`
	AudioRTP    uint64 `json:"audioRtp"`
	VideoRTP    uint64 `json:"videoRtp"`
	VideoFrames uint64 `json:"videoFrames"`
	KeyFrames   uint64 `json:"keyFrames"`
	LastKey     []byte `json:"lastKey"`
}

type probe struct {
	mu    sync.Mutex
	media measurement
}

func (p *probe) read(track *webrtc.TrackRemote) {
	video := track.Kind() == webrtc.RTPCodecTypeVideo
	var frames *samplebuilder.SampleBuilder
	if video {
		frames = samplebuilder.New(32, &codecs.VP8Packet{}, track.Codec().ClockRate)
	}
	for {
		packet, _, err := track.ReadRTP()
		if err != nil {
			return
		}
		p.mu.Lock()
		if video {
			p.media.VideoSSRC = uint32(track.SSRC())
			p.media.VideoRTP++
			frames.Push(packet)
			for sample := frames.Pop(); sample != nil; sample = frames.Pop() {
				p.media.VideoFrames++
				if len(sample.Data) >= 10 && sample.Data[0]&1 == 0 && bytes.Equal(sample.Data[3:6], []byte{0x9d, 0x01, 0x2a}) {
					p.media.KeyFrames++
					p.media.LastKey = append([]byte(nil), sample.Data...)
				}
			}
		} else {
			p.media.AudioSSRC = uint32(track.SSRC())
			p.media.AudioRTP++
		}
		p.mu.Unlock()
	}
}

func (p *probe) snapshot() measurement {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.media
}

func newSubscriber() (*webrtc.PeerConnection, error) {
	media := &webrtc.MediaEngine{}
	if err := media.RegisterCodec(webrtc.RTPCodecParameters{
		RTPCodecCapability: webrtc.RTPCodecCapability{MimeType: webrtc.MimeTypeOpus, ClockRate: 48000, Channels: 2},
		PayloadType:        111,
	}, webrtc.RTPCodecTypeAudio); err != nil {
		return nil, err
	}
	if err := media.RegisterCodec(webrtc.RTPCodecParameters{
		RTPCodecCapability: webrtc.RTPCodecCapability{MimeType: webrtc.MimeTypeVP8, ClockRate: 90000,
			RTCPFeedback: []webrtc.RTCPFeedback{{Type: "ccm", Parameter: "fir"}}},
		PayloadType: 96,
	}, webrtc.RTPCodecTypeVideo); err != nil {
		return nil, err
	}
	registry := &interceptor.Registry{}
	if err := webrtc.RegisterDefaultInterceptors(media, registry); err != nil {
		return nil, err
	}
	settings := webrtc.SettingEngine{}
	settings.SetNetworkTypes([]webrtc.NetworkType{webrtc.NetworkTypeUDP4})
	settings.SetIncludeLoopbackCandidate(true)
	settings.SetIPFilter(func(ip net.IP) bool { return ip.Equal(net.IPv4(127, 0, 0, 1)) })
	return webrtc.NewAPI(webrtc.WithMediaEngine(media), webrtc.WithInterceptorRegistry(registry), webrtc.WithSettingEngine(settings)).
		NewPeerConnection(webrtc.Configuration{})
}

func run() error {
	peer, err := newSubscriber()
	if err != nil {
		return err
	}
	defer peer.Close()
	for _, kind := range []webrtc.RTPCodecType{webrtc.RTPCodecTypeAudio, webrtc.RTPCodecTypeVideo} {
		if _, err := peer.AddTransceiverFromKind(kind, webrtc.RTPTransceiverInit{Direction: webrtc.RTPTransceiverDirectionRecvonly}); err != nil {
			return err
		}
	}
	var p probe
	peer.OnTrack(func(track *webrtc.TrackRemote, _ *webrtc.RTPReceiver) { go p.read(track) })
	input, output := json.NewDecoder(os.Stdin), json.NewEncoder(os.Stdout)
	for {
		var command struct {
			Type     string `json:"type"`
			SDP      string `json:"sdp"`
			Target   string `json:"target"`
			Sequence uint8  `json:"sequence"`
		}
		if err := input.Decode(&command); err != nil {
			return err
		}
		var reply map[string]any
		switch command.Type {
		case "offer":
			offer, err := peer.CreateOffer(nil)
			if err != nil {
				return err
			}
			gathered := webrtc.GatheringCompletePromise(peer)
			if err := peer.SetLocalDescription(offer); err != nil {
				return err
			}
			select {
			case <-gathered:
			case <-time.After(5 * time.Second):
				return fmt.Errorf("FIR subscriber ICE gathering timed out")
			}
			reply = map[string]any{"type": "offer", "sdp": peer.LocalDescription().SDP}
		case "answer":
			if err := peer.SetRemoteDescription(webrtc.SessionDescription{Type: webrtc.SDPTypeAnswer, SDP: command.SDP}); err != nil {
				return err
			}
			reply = map[string]any{"type": "answer_set"}
		case "snapshot":
			reply = map[string]any{"type": "snapshot", "state": peer.ConnectionState().String(), "media": p.snapshot()}
		case "fir":
			media := p.snapshot()
			target := media.VideoSSRC
			if command.Target == "audio" {
				target = media.AudioSSRC
			} else if command.Target != "video" {
				return fmt.Errorf("unexpected FIR target %q", command.Target)
			}
			if peer.ConnectionState() != webrtc.PeerConnectionStateConnected || target == 0 {
				return fmt.Errorf("FIR requires a connected subscriber and an observed RTP SSRC")
			}
			const reporterSSRC uint32 = 701115
			if err := peer.WriteRTCP([]rtcp.Packet{&rtcp.FullIntraRequest{
				SenderSSRC: reporterSSRC,
				FIR:        []rtcp.FIREntry{{SSRC: target, SequenceNumber: command.Sequence}},
			}}); err != nil {
				return err
			}
			reply = map[string]any{"type": "fir_sent", "targetSsrc": target, "sequence": command.Sequence}
		case "finish":
			return output.Encode(map[string]any{"type": "finished"})
		default:
			return fmt.Errorf("unknown FIR command %q", command.Type)
		}
		if err := output.Encode(reply); err != nil {
			return err
		}
	}
}

func main() {
	if err := run(); err != nil {
		log.Fatal(err)
	}
}
