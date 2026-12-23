package test

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"strings"
	"testing"
)

func TestSoakRoomCommandsRetireOnlySelectedRoom(t *testing.T) {
	first, retireFirst := context.WithCancelCause(context.Background())
	other, retireOther := context.WithCancelCause(context.Background())
	input := json.NewDecoder(strings.NewReader(`{"action":"retire-room","room":2}`))
	err := readSoakRoomCommands(input, map[int]context.CancelCauseFunc{2: retireFirst, 4: retireOther})
	if !errors.Is(err, io.EOF) || !errors.Is(context.Cause(first), errSoakRoomRetired) || other.Err() != nil {
		t.Fatalf("pipe outcome=%v, selected=%v, other=%v", err, context.Cause(first), context.Cause(other))
	}
}

func TestSoakRoomCommandsRejectRepeatedOrUnknownRoom(t *testing.T) {
	for _, payload := range []string{
		`{"action":"retire-room","room":2}{"action":"retire-room","room":2}`,
		`{"action":"retire-room","room":5}`,
		`{"action":"retire-room","room":2,"other":true}`,
	} {
		other, retireOther := context.WithCancelCause(context.Background())
		_, retireFirst := context.WithCancelCause(context.Background())
		err := readSoakRoomCommands(json.NewDecoder(strings.NewReader(payload)), map[int]context.CancelCauseFunc{2: retireFirst, 4: retireOther})
		if err == nil || errors.Is(err, io.EOF) || other.Err() != nil {
			t.Fatalf("invalid command outcome=%v, other=%v", err, context.Cause(other))
		}
	}
}
