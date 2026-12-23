// Collaboration authority wire protocol shared by the media runtime and its probes.
package sfu

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"
)

const p0LeaseLifetime = 2 * time.Second
const p0AuthorityRequestTimeout = 1500 * time.Millisecond
const p0MaxAuthorityResponse = 32 * 1024

type P0LeaseCheck struct {
	CallID         string `json:"call_id"`
	RoomGeneration int64  `json:"room_generation"`
	ParticipantID  string `json:"participant_id"`
	SeatGeneration int64  `json:"seat_generation"`
}

func P0ParseLeaseScope(room, identity string) (P0LeaseCheck, bool) {
	callID, roomGeneration, roomValid := p0ScopePart(room, "rtc_")
	participantID, seatGeneration, identityValid := p0ScopePart(identity, "p_")
	return P0LeaseCheck{
		CallID: callID, RoomGeneration: roomGeneration,
		ParticipantID: participantID, SeatGeneration: seatGeneration,
	}, roomValid && identityValid
}

func p0ScopePart(value, prefix string) (string, int64, bool) {
	scope, hasPrefix := strings.CutPrefix(value, prefix)
	id, generation, separated := strings.Cut(scope, "_")
	if !hasPrefix || !separated {
		return "", 0, false
	}
	idNumber, idErr := strconv.ParseInt(id, 10, 64)
	epoch, epochErr := strconv.ParseInt(generation, 10, 64)
	valid := idErr == nil && epochErr == nil && idNumber > 0 && epoch > 0 &&
		strconv.FormatInt(idNumber, 10) == id && strconv.FormatInt(epoch, 10) == generation
	return id, epoch, valid
}

type P0LeaseRenewal struct {
	Check P0LeaseCheck
	Lease *MediaLease
}

type p0AuthorityResponse struct {
	Nonce  string            `json:"nonce"`
	Checks []p0LeaseDecision `json:"checks"`
}

type p0LeaseDecision struct {
	P0LeaseCheck
	Allowed *bool `json:"allowed"`
}

type P0LeaseAuthority struct {
	client   *http.Client
	endpoint string
	token    string
}

func P0NewLeaseAuthority(baseURL, token string) (*P0LeaseAuthority, error) {
	endpoint, err := url.Parse(baseURL)
	if err != nil || endpoint.Hostname() == "" || endpoint.User != nil ||
		(endpoint.Scheme != "http" && endpoint.Scheme != "https") ||
		(endpoint.Path != "" && endpoint.Path != "/") ||
		endpoint.RawQuery != "" || endpoint.Fragment != "" || token == "" {
		return nil, errors.New("invalid RTC authority configuration")
	}
	endpoint.Path = "/internal/v1/rtc/lease-checks"
	transport := &http.Transport{
		DialContext:         (&net.Dialer{Timeout: p0AuthorityRequestTimeout, KeepAlive: 30 * time.Second}).DialContext,
		ForceAttemptHTTP2:   true,
		IdleConnTimeout:     30 * time.Second,
		MaxIdleConnsPerHost: 4,
	}
	return &P0LeaseAuthority{
		client: &http.Client{
			Transport:     transport,
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		},
		endpoint: endpoint.String(),
		token:    token,
	}, nil
}

func (authority *P0LeaseAuthority) Close() {
	authority.client.CloseIdleConnections()
}

func (authority *P0LeaseAuthority) Admit(ctx context.Context, check P0LeaseCheck) (bool, error) {
	lease := &MediaLease{}
	if err := authority.Renew(ctx, []P0LeaseRenewal{{Check: check, Lease: lease}}); err != nil {
		return false, err
	}
	return lease.activeAt(time.Now()), nil
}

func (authority *P0LeaseAuthority) Renew(ctx context.Context, renewals []P0LeaseRenewal) error {
	if len(renewals) < 1 || len(renewals) > 100 {
		return errors.New("invalid RTC renewal batch size")
	}
	checks := make([]P0LeaseCheck, len(renewals))
	unique := make(map[*MediaLease]struct{}, len(renewals))
	for index, renewal := range renewals {
		_, seen := unique[renewal.Lease]
		if renewal.Lease == nil || seen {
			return errors.New("invalid RTC renewal lease reference")
		}
		unique[renewal.Lease] = struct{}{}
		checks[index] = renewal.Check
	}
	var random [16]byte
	if _, err := rand.Read(random[:]); err != nil {
		return errors.New("could not create RTC renewal nonce")
	}
	nonce := hex.EncodeToString(random[:])
	payload, err := json.Marshal(struct {
		Nonce  string         `json:"nonce"`
		Checks []P0LeaseCheck `json:"checks"`
	}{nonce, checks})
	if err != nil {
		return errors.New("could not encode RTC renewal")
	}
	revisions := make([]uint64, len(renewals))
	for index, renewal := range renewals {
		revisions[index] = renewal.Lease.beginRenewal()
	}

	started := time.Now()
	ctx, cancel := context.WithDeadline(ctx, started.Add(p0AuthorityRequestTimeout))
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, authority.endpoint, bytes.NewReader(payload))
	if err != nil {
		return errors.New("could not create RTC authority request")
	}
	request.Header.Set("Authorization", "Bearer "+authority.token)
	request.Header.Set("Content-Type", "application/json")
	response, err := authority.client.Do(request)
	if err != nil {
		return errors.New("RTC authority unavailable")
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return errors.New("RTC authority denied the request")
	}
	data, err := io.ReadAll(io.LimitReader(response.Body, p0MaxAuthorityResponse+1))
	if err != nil || len(data) > p0MaxAuthorityResponse {
		return errors.New("invalid RTC authority response size")
	}
	decisions, err := decodeP0AuthorityResponse(data, nonce, checks)
	if err != nil {
		return err
	}
	deadline := started.Add(p0LeaseLifetime)
	if ctx.Err() != nil || !time.Now().Before(deadline) {
		return errors.New("RTC authority response expired")
	}
	for index, renewal := range renewals {
		var permittedUntil *time.Time
		if *decisions[index].Allowed {
			permittedUntil = &deadline
		}
		renewal.Lease.settleRenewal(revisions[index], permittedUntil)
	}
	return nil
}

func decodeP0AuthorityResponse(data []byte, nonce string, checks []P0LeaseCheck) ([]p0LeaseDecision, error) {
	var response p0AuthorityResponse
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&response); err != nil || response.Nonce != nonce || len(response.Checks) != len(checks) {
		return nil, errors.New("RTC authority response did not match the request")
	}
	for index, decision := range response.Checks {
		if decision.P0LeaseCheck != checks[index] || decision.Allowed == nil {
			return nil, errors.New("RTC authority response had an invalid lease decision")
		}
	}
	if err := decoder.Decode(new(any)); err != io.EOF {
		return nil, errors.New("RTC authority response had trailing data")
	}
	return response.Checks, nil
}
