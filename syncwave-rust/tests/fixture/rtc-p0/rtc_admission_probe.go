// Isolated P0 overlay for the pinned LiveKit service. This is not a deployment config.
package service

import (
	"context"
	"errors"
	"net/http"
	"os"
	"sync"

	"github.com/livekit/livekit-server/pkg/sfu"
	"github.com/livekit/protocol/auth"
)

var p0AdmissionAuthority = sync.OnceValues(func() (*sfu.P0LeaseAuthority, error) {
	switch os.Getenv("SYNCWAVE_RTC_P0_ADMISSION") {
	case "":
		return nil, nil
	case "1":
		return sfu.P0NewLeaseAuthority(os.Getenv("SYNCWAVE_RTC_AUTHORITY_URL"), os.Getenv("SYNCWAVE_RTC_AUTHORITY_TOKEN"))
	default:
		return nil, errors.New("invalid RTC admission probe mode")
	}
})

func p0AuthorizeRTC(ctx context.Context, claims *auth.ClaimGrants) (int, error) {
	authority, err := p0AdmissionAuthority()
	if err != nil {
		return http.StatusServiceUnavailable, errors.New("RTC admission unavailable")
	}
	if authority == nil {
		return http.StatusOK, nil
	}
	if !claims.Video.RoomJoin {
		return http.StatusForbidden, errors.New("RTC admission denied")
	}
	scope, valid := sfu.P0ParseLeaseScope(claims.Video.Room, claims.Identity)
	if !valid {
		return http.StatusForbidden, errors.New("RTC admission denied")
	}
	allowed, err := authority.Admit(ctx, scope)
	if err != nil {
		return http.StatusServiceUnavailable, errors.New("RTC admission unavailable")
	}
	if !allowed {
		return http.StatusForbidden, errors.New("RTC admission denied")
	}
	return http.StatusOK, nil
}
