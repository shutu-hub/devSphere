// Compiled into the pinned LiveKit service by the protected candidate overlay.
package service

import (
	"context"
	"errors"
	"net/http"

	"github.com/livekit/livekit-server/pkg/sfu"
	"github.com/livekit/protocol/auth"
)

func authorizeSyncwaveRTC(ctx context.Context, claims *auth.ClaimGrants) (int, error) {
	if !claims.Video.RoomJoin {
		return http.StatusForbidden, errors.New("RTC admission denied")
	}
	allowed, err := sfu.CheckSyncwaveRTCAdmission(ctx, claims.Video.Room, claims.Identity)
	if err != nil {
		return http.StatusServiceUnavailable, errors.New("RTC admission unavailable")
	}
	if !allowed {
		return http.StatusForbidden, errors.New("RTC admission denied")
	}
	return http.StatusOK, nil
}

func syncwaveSignalRoutes(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/":
			if r.Method == http.MethodGet {
				next.ServeHTTP(w, r)
				return
			}
		case "/rtc", "/rtc/v1", "/rtc/validate", "/rtc/v1/validate":
			if r.Method == http.MethodGet || r.Method == http.MethodOptions {
				next.ServeHTTP(w, r)
				return
			}
		}
		http.NotFound(w, r)
	})
}
