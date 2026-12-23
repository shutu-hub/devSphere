// Compiled into the pinned LiveKit service by the protected candidate overlay.
package service

import (
	"crypto/subtle"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/netip"
	"strconv"
	"strings"
	"time"

	"github.com/livekit/livekit-server/pkg/sfu"
	"github.com/livekit/protocol/livekit"
	"github.com/livekit/protocol/logger"
)

const syncwaveObservationsPath = "/internal/v1/rtc/room-observations"
const syncwaveObservationRoomLimit = 32

type syncwaveObservationRequest struct {
	Nonce string   `json:"nonce"`
	Rooms []string `json:"rooms"`
}

type syncwaveActiveParticipant struct {
	Identity   string `json:"identity"`
	SID        string `json:"sid"`
	JoinedAtMS int64  `json:"joined_at_ms"`
}

type syncwaveRoomObservation struct {
	Room         string                      `json:"room"`
	Participants []syncwaveActiveParticipant `json:"participants"`
}

type syncwaveObservationResponse struct {
	Nonce string                    `json:"nonce"`
	Rooms []syncwaveRoomObservation `json:"rooms"`
}

func (s *LivekitServer) StartSyncwaveObservations(bind, token, authorityToken string) (func(), error) {
	if bind == "" && token == "" {
		return func() {}, nil
	}
	address, err := netip.ParseAddrPort(bind)
	if err != nil || address.Port() == 0 || (!address.Addr().IsPrivate() && !address.Addr().IsLoopback()) ||
		len(token) < 32 || len(token) > 256 || token == authorityToken {
		return nil, errors.New("invalid RTC observation configuration")
	}
	for i := 0; i < len(token); i++ {
		if token[i] < 33 || token[i] > 126 {
			return nil, errors.New("invalid RTC observation credential")
		}
	}
	for _, secret := range s.config.Keys {
		if secret == token {
			return nil, errors.New("RTC observation credential is shared")
		}
	}
	listener, err := net.Listen("tcp", address.String())
	if err != nil {
		return nil, errors.New("could not bind RTC observation listener")
	}
	gate := make(chan struct{}, 8)
	mux := http.NewServeMux()
	mux.HandleFunc("POST "+syncwaveObservationsPath, func(w http.ResponseWriter, r *http.Request) {
		values := r.Header.Values("Authorization")
		if len(values) != 1 || subtle.ConstantTimeCompare([]byte(values[0]), []byte("Bearer "+token)) != 1 {
			http.Error(w, "unauthorized", http.StatusUnauthorized)
			return
		}
		select {
		case gate <- struct{}{}:
			defer func() { <-gate }()
		default:
			http.Error(w, "unavailable", http.StatusServiceUnavailable)
			return
		}
		s.syncwaveObserveRooms(w, r)
	})
	server := &http.Server{
		Handler: mux, ReadHeaderTimeout: 750 * time.Millisecond, ReadTimeout: time.Second,
		WriteTimeout: time.Second, IdleTimeout: 10 * time.Second, MaxHeaderBytes: 8 * 1024,
	}
	done := make(chan struct{})
	go func() {
		defer close(done)
		if err := server.Serve(listener); !errors.Is(err, http.ErrServerClosed) {
			logger.Errorw("RTC observation listener stopped", nil)
		}
	}()
	return func() {
		_ = server.Close()
		<-done
	}, nil
}

func (s *LivekitServer) syncwaveObserveRooms(w http.ResponseWriter, r *http.Request) {
	if !s.IsRunning() {
		http.Error(w, "unavailable", http.StatusServiceUnavailable)
		return
	}
	decoder := json.NewDecoder(http.MaxBytesReader(w, r.Body, 4096))
	decoder.DisallowUnknownFields()
	var request syncwaveObservationRequest
	if decoder.Decode(&request) != nil || decoder.Decode(new(any)) != io.EOF || !request.valid() {
		http.Error(w, "invalid request", http.StatusBadRequest)
		return
	}
	response := syncwaveObservationResponse{Nonce: request.Nonce, Rooms: make([]syncwaveRoomObservation, 0, len(request.Rooms))}
	for _, name := range request.Rooms {
		listed, err := s.roomManager.ListParticipants(r.Context(), &livekit.ListParticipantsRequest{Room: name})
		if (err != nil && !errors.Is(err, ErrRoomNotFound)) || r.Context().Err() != nil {
			http.Error(w, "unavailable", http.StatusServiceUnavailable)
			return
		}
		observed := syncwaveRoomObservation{Room: name, Participants: []syncwaveActiveParticipant{}}
		for _, participant := range listed.GetParticipants() {
			if participant.GetState() != livekit.ParticipantInfo_ACTIVE {
				continue
			}
			if _, valid := sfu.P0ParseLeaseScope(name, participant.GetIdentity()); !valid || len(observed.Participants) == 16 {
				http.Error(w, "unavailable", http.StatusServiceUnavailable)
				return
			}
			observed.Participants = append(observed.Participants, syncwaveActiveParticipant{
				Identity: participant.GetIdentity(), SID: participant.GetSid(), JoinedAtMS: participant.GetJoinedAtMs(),
			})
		}
		response.Rooms = append(response.Rooms, observed)
	}
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	_ = json.NewEncoder(w).Encode(response)
}

func (r *syncwaveObservationRequest) valid() bool {
	if len(r.Nonce) != 32 || len(r.Rooms) == 0 || len(r.Rooms) > syncwaveObservationRoomLimit {
		return false
	}
	for i := 0; i < len(r.Nonce); i++ {
		b := r.Nonce[i]
		if !('0' <= b && b <= '9') && !('a' <= b && b <= 'f') {
			return false
		}
	}
	seen := make(map[string]bool, len(r.Rooms))
	for _, room := range r.Rooms {
		if seen[room] || !validSyncwaveObservationRoom(room) {
			return false
		}
		seen[room] = true
	}
	return true
}

func validSyncwaveObservationRoom(room string) bool {
	scope, ok := strings.CutPrefix(room, "rtc_")
	if !ok {
		return false
	}
	call, generation, ok := strings.Cut(scope, "_")
	if !ok {
		return false
	}
	for _, field := range []string{call, generation} {
		n, err := strconv.ParseInt(field, 10, 64)
		if err != nil || n <= 0 || strconv.FormatInt(n, 10) != field {
			return false
		}
	}
	return true
}
