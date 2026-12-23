// Included by the P0 overlay as an SFU package test.
package sfu

import (
	"strings"
	"testing"
	"time"
)

func TestP0AuthorityAcceptsOnlyCompleteMatchingDecisions(t *testing.T) {
	const nonce = "0a6f67063949706cee03929c7d133d2c"
	checks := []P0LeaseCheck{
		{CallID: "91", RoomGeneration: 3, ParticipantID: "201", SeatGeneration: 2},
		{CallID: "92", RoomGeneration: 1, ParticipantID: "104", SeatGeneration: 5},
	}
	valid := `{"nonce":"` + nonce + `","checks":[
		{"call_id":"91","room_generation":3,"participant_id":"201","seat_generation":2,"allowed":true},
		{"call_id":"92","room_generation":1,"participant_id":"104","seat_generation":5,"allowed":false}
	]}`
	decisions, err := decodeP0AuthorityResponse([]byte(valid), nonce, checks)
	if err != nil || len(decisions) != 2 || !*decisions[0].Allowed || *decisions[1].Allowed {
		t.Fatal("valid allow/deny decisions were not returned", err)
	}
	for name, response := range map[string]string{
		"old nonce":        strings.Replace(valid, nonce, strings.Repeat("a", 32), 1),
		"stale generation": strings.Replace(valid, `"seat_generation":5`, `"seat_generation":4`, 1),
		"wrong user":       strings.Replace(valid, `"participant_id":"201"`, `"participant_id":"104"`, 1),
		"omitted decision": strings.Replace(valid, `,"allowed":false`, "", 1),
		"extra field":      strings.Replace(valid, `"allowed":true`, `"allowed":true,"extra":true`, 1),
		"trailing value":   valid + `{}`,
	} {
		t.Run(name, func(t *testing.T) {
			if _, err := decodeP0AuthorityResponse([]byte(response), nonce, checks); err == nil {
				t.Fatal("invalid authority response was accepted")
			}
		})
	}
	if _, err := decodeP0AuthorityResponse([]byte(valid), nonce, checks[:1]); err == nil {
		t.Fatal("extra decision was accepted")
	}
}

func TestP0LeaseFencesLateResponsesAndExpires(t *testing.T) {
	lease := &P0EgressLease{}
	start := time.Now()
	deadline := start.Add(p0LeaseLifetime)
	if lease.activeAt(start) {
		t.Fatal("unissued lease was active")
	}
	lease.settleRenewal(lease.beginRenewal(), &deadline)
	if !lease.activeAt(deadline.Add(-time.Nanosecond)) || lease.activeAt(deadline) {
		t.Fatal("lease did not expire at the monotonic deadline")
	}
	old := lease.beginRenewal()
	current := lease.beginRenewal()
	lease.settleRenewal(current, nil)
	lease.settleRenewal(old, &deadline)
	if lease.activeAt(start) {
		t.Fatal("late allow resurrected an explicitly denied lease")
	}
	lease.settleRenewal(lease.beginRenewal(), &deadline)
	lease.beginRenewal()
	if !lease.activeAt(start) || lease.activeAt(deadline) {
		t.Fatal("unanswered renewal changed the existing lease deadline")
	}
	lease.close()
	lease.settleRenewal(lease.beginRenewal(), &deadline)
	if lease.activeAt(start) {
		t.Fatal("a detached lease accepted a later refresh")
	}
}

func TestP0AuthorityParsesOnlyCanonicalScopes(t *testing.T) {
	scope, valid := P0ParseLeaseScope("rtc_1001_2", "p_2002_3")
	if !valid || scope != (P0LeaseCheck{CallID: "1001", RoomGeneration: 2, ParticipantID: "2002", SeatGeneration: 3}) {
		t.Fatal("valid lease scope was rejected")
	}
	for _, candidate := range []struct{ room, identity string }{
		{"room_1001_2", "p_2002_3"},
		{"rtc_01001_2", "p_2002_3"},
		{"rtc_1001_0", "p_2002_3"},
		{"rtc_1001_2", "p_2002_3_1"},
		{"rtc_1001_2", "p_2002_-1"},
		{"rtc_1001_2", "p_9223372036854775808_3"},
	} {
		if _, valid := P0ParseLeaseScope(candidate.room, candidate.identity); valid {
			t.Fatal("noncanonical lease scope was accepted")
		}
	}
}
