package test

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
)

var errSoakRoomRetired = errors.New("planned soak room retirement")

type soakRoomCommand struct {
	Action string `json:"action"`
	Room   *int   `json:"room"`
}

// The pipe is the isolated load controller's command channel. Each permitted
// room can retire once. EOF or an invalid command ends the shared observation.
func readSoakRoomCommands(input *json.Decoder, allowed map[int]context.CancelCauseFunc) error {
	input.DisallowUnknownFields()
	for {
		var command soakRoomCommand
		if err := input.Decode(&command); err != nil {
			return err
		}
		if command.Action != "retire-room" || command.Room == nil {
			return fmt.Errorf("invalid soak control command")
		}
		retire, ok := allowed[*command.Room]
		if !ok {
			return fmt.Errorf("room is not authorized for retirement")
		}
		delete(allowed, *command.Room)
		retire(errSoakRoomRetired)
	}
}
