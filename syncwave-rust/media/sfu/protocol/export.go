// Exports the wire descriptors from the pinned LiveKit module. Run from that module.
package main

import (
	"log"
	"os"

	"github.com/livekit/protocol/livekit"
	"google.golang.org/protobuf/proto"
	"google.golang.org/protobuf/reflect/protodesc"
	"google.golang.org/protobuf/reflect/protoreflect"
	"google.golang.org/protobuf/types/descriptorpb"
)

func main() {
	if len(os.Args) != 2 {
		log.Fatal("expected a descriptor output path")
	}
	descriptors := &descriptorpb.FileDescriptorSet{}
	seen := map[string]bool{}
	var collect func(protoreflect.FileDescriptor)
	collect = func(file protoreflect.FileDescriptor) {
		if seen[file.Path()] {
			return
		}
		seen[file.Path()] = true
		dependencies := file.Imports()
		for i := 0; i < dependencies.Len(); i++ {
			collect(dependencies.Get(i).FileDescriptor)
		}
		descriptors.File = append(descriptors.File, protodesc.ToFileDescriptorProto(file))
	}
	collect(livekit.File_livekit_rtc_proto)
	collect(livekit.File_livekit_room_proto)
	wire, err := proto.MarshalOptions{Deterministic: true}.Marshal(descriptors)
	if err != nil {
		log.Fatal(err)
	}
	if err := os.WriteFile(os.Args[1], wire, 0644); err != nil {
		log.Fatal(err)
	}
}
