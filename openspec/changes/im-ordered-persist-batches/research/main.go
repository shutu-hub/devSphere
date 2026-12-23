package main

import (
	"encoding/json"
	"errors"
	"log"
	"os"
	"time"

	"github.com/nats-io/nats.go"
)

const (
	endpoint = "nats://127.0.0.1:39226"
	server   = "syncwave-ordered-batch-probe"
	consumer = "persist-s0"
)

func must(err error) {
	if err != nil {
		log.Fatal(err)
	}
}

func require(ok bool, why string) {
	if !ok {
		log.Fatal(why)
	}
}

func connect(name string) *nats.Conn {
	return connectActor(name, "probe-admin", "local-probe-admin")
}

func connectActor(name, user, password string, additional ...nats.Option) *nats.Conn {
	options := []nats.Option{nats.Name(name), nats.UserInfo(user, password), nats.NoReconnect(), nats.Timeout(3 * time.Second)}
	c, err := nats.Connect(endpoint, append(options, additional...)...)
	must(err)
	require(c.ConnectedServerName() == server, "unexpected broker identity")
	require(c.ConnectedServerVersion() == "2.11.8", "unexpected broker version")
	return c
}

func event(data string, seq uint64) map[string]any {
	return map[string]any{"label": data, "streamSeq": seq}
}

func firstStored(conn *nats.Conn, stream, subject string) map[string]any {
	request, err := json.Marshal(map[string]any{"seq": 1, "next_by_subj": subject})
	must(err)
	reply, err := conn.Request("$JS.API.STREAM.MSG.GET."+stream, request, 3*time.Second)
	must(err)
	var response struct {
		Error   *nats.APIError `json:"error"`
		Message struct {
			Subject  string `json:"subject"`
			Sequence uint64 `json:"seq"`
			Data     []byte `json:"data"`
		} `json:"message"`
	}
	must(json.Unmarshal(reply.Data, &response))
	if response.Error != nil {
		log.Fatal(response.Error)
	}
	require(response.Message.Subject == subject, "head lookup returned a different shard")
	return event(string(response.Message.Data), response.Message.Sequence)
}

func bind(conn *nats.Conn, stream, subject string) *nats.Subscription {
	js, err := conn.JetStream()
	must(err)
	sub, err := js.PullSubscribe(subject, consumer, nats.Bind(stream, consumer))
	must(err)
	return sub
}

func fetch(sub *nats.Subscription, count int) []*nats.Msg {
	items, err := sub.Fetch(count, nats.MaxWait(2*time.Second))
	must(err)
	require(len(items) == count, "incomplete broker delivery")
	return items
}

func received(message *nats.Msg) map[string]any {
	md, err := message.Metadata()
	must(err)
	result := event(string(message.Data), md.Sequence.Stream)
	result["deliveries"] = md.NumDelivered
	return result
}

func printResult(result map[string]any) {
	must(json.NewEncoder(os.Stdout).Encode(result))
}

func beforeRestart() {
	conn := connect("probe-publisher")
	defer conn.Close()
	js, err := conn.JetStream()
	must(err)
	for _, test := range []struct {
		name    string
		pending int
	}{
		{"OP_SINGLE", 1},
		{"OP_BATCH", 8},
	} {
		prefix := "probe.persist." + test.name
		shard := prefix + ".s0"
		_, err = js.AddStream(&nats.StreamConfig{
			Name: test.name, Subjects: []string{prefix + ".*"},
			Retention: nats.WorkQueuePolicy, Discard: nats.DiscardNew,
			Storage: nats.FileStorage, MaxBytes: 1048576,
		})
		must(err)
		_, err = js.AddConsumer(test.name, &nats.ConsumerConfig{
			Durable: consumer, AckPolicy: nats.AckExplicitPolicy,
			FilterSubject: shard, MaxAckPending: test.pending, AckWait: 30 * time.Second,
		})
		must(err)
		_, err = js.Publish(shard, []byte("A"))
		must(err)
		_, err = js.Publish(prefix+".s1", []byte("other-shard"))
		must(err)
		_, err = js.Publish(shard, []byte("B"))
		must(err)

		original := connect("probe-original-worker")
		sub := bind(original, test.name, shard)
		fetched := 1
		if test.pending > 1 {
			fetched = 2
		}
		held := fetch(sub, fetched)
		if test.pending > 1 {
			must(held[0].AckSync())
		}
		original.Close()
		_, err = js.Publish(shard, []byte("C"))
		must(err)
		takeover := connect("probe-takeover")
		next := bind(takeover, test.name, shard)
		result := map[string]any{
			"stream": test.name, "maxAckPending": test.pending,
			"firstStored": firstStored(conn, test.name, shard),
		}
		if test.pending == 1 {
			_, err = next.Fetch(1, nats.MaxWait(300*time.Millisecond))
			require(errors.Is(err, nats.ErrTimeout), "the single-pending baseline allowed a later input")
			result["takeoverBeforeAckWait"] = "timeout"
		} else {
			result["takeoverBeforeAckWait"] = received(fetch(next, 1)[0])
		}
		takeover.Close()
		printResult(result)
	}
}

func afterRestart() {
	conn := connect("probe-restarted-broker")
	defer conn.Close()
	js, err := conn.JetStream()
	must(err)
	info, err := js.ConsumerInfo("OP_BATCH", consumer)
	must(err)
	shard := "probe.persist.OP_BATCH.s0"
	_, err = js.Publish(shard, []byte("D"))
	must(err)
	next := bind(conn, "OP_BATCH", shard)
	items, err := next.Fetch(1, nats.MaxWait(2*time.Second))
	result := map[string]any{
		"afterBrokerRestart": true, "pendingBeforeNewInput": info.NumAckPending,
		"firstStored": firstStored(conn, "OP_BATCH", shard),
	}
	if err == nil && len(items) == 1 {
		result["delivery"] = received(items[0])
	} else if errors.Is(err, nats.ErrTimeout) {
		result["delivery"] = "timeout"
	} else {
		must(err)
		log.Fatal("unexpected delivery count")
	}
	printResult(result)
}

func verifySaturatedTakeover() {
	const stream = "OP_SATURATED"
	const subject = "probe.saturated.s0"
	admin := connect("probe-saturated-publisher")
	defer admin.Close()
	js, err := admin.JetStream()
	must(err)
	_, err = js.AddStream(&nats.StreamConfig{
		Name: stream, Subjects: []string{"probe.saturated.*"},
		Retention: nats.WorkQueuePolicy, Discard: nats.DiscardNew,
		Storage: nats.FileStorage, MaxBytes: 1048576,
	})
	must(err)
	_, err = js.AddConsumer(stream, &nats.ConsumerConfig{
		Durable: consumer, AckPolicy: nats.AckExplicitPolicy,
		FilterSubject: subject, MaxAckPending: 8, AckWait: 5 * time.Second,
	})
	must(err)
	labels := []string{"A", "B", "C", "D", "E", "F", "G", "H", "I"}
	sequences := make(map[string]uint64, len(labels))
	for _, label := range labels {
		if label == "B" {
			_, err = js.Publish("probe.saturated.s1", []byte("other shard"))
			must(err)
		}
		ack, err := js.Publish(subject, []byte(label))
		must(err)
		sequences[label] = ack.Sequence
	}
	original := connect("probe-saturated-original")
	initial := fetch(bind(original, stream, subject), 2)
	printResult(map[string]any{"scenario": "saturated_initial", "deliveries": []any{received(initial[0]), received(initial[1])}})
	for index, label := range labels[:2] {
		requireDelivery(initial[index], label, sequences[label])
	}
	original.Close()
	takeover := connect("probe-saturated-takeover")
	defer takeover.Close()
	sub := bind(takeover, stream, subject)
	later := fetch(sub, 6)
	laterEvents := make([]map[string]any, 0, len(later))
	for _, message := range later {
		laterEvents = append(laterEvents, received(message))
	}
	printResult(map[string]any{"scenario": "saturated_newer_deliveries", "deliveries": laterEvents})
	for index, label := range labels[2:8] {
		requireDelivery(later[index], label, sequences[label])
	}
	info, err := js.ConsumerInfo(stream, consumer)
	must(err)
	require(info.NumAckPending == 8 && info.NumPending == 1, "pending window did not saturate")
	oldest := firstStored(admin, stream, subject)
	require(oldest["label"] == "A", "stored shard head changed without acknowledgement")
	_, err = sub.Fetch(1, nats.MaxWait(250*time.Millisecond))
	require(errors.Is(err, nats.ErrTimeout), "new event was delivered while all pending slots were occupied")
	retries := make(map[uint64]*nats.Msg, 2)
	var redeliveryOrder []map[string]any
	deadline := time.Now().Add(8 * time.Second)
	for retries[sequences["A"]] == nil || retries[sequences["B"]] == nil {
		require(time.Now().Before(deadline), "redelivery stalled while the pending window was full")
		items, err := sub.Fetch(1, nats.MaxWait(time.Until(deadline)))
		must(err)
		require(len(items) == 1, "missing redelivery")
		message := items[0]
		redelivery := received(message)
		redeliveryOrder = append(redeliveryOrder, redelivery)
		require(redelivery["deliveries"].(uint64) > 1, "a new input passed a full pending window")
		sequence := streamSequence(message)
		if sequence == sequences["A"] || sequence == sequences["B"] {
			retries[sequence] = message
		}
	}
	for _, label := range labels[:2] {
		message := retries[sequences[label]]
		requireDelivery(message, label, sequences[label])
		head := firstStored(admin, stream, subject)
		require(head["label"] == label, "confirmed prefix did not match the filtered head")
		must(message.AckSync())
	}
	remaining := firstStored(admin, stream, subject)
	require(remaining["label"] == "C", "confirmed beyond the recovered prefix")
	printResult(map[string]any{
		"scenario": "saturated_takeover", "ackPending": info.NumAckPending,
		"firstStored": oldest, "redeliveryOrder": redeliveryOrder, "firstRemaining": remaining,
	})
}

func main() {
	require(len(os.Args) == 2, "use before-restart, after-restart, transactions, saturation or ownership")
	switch os.Args[1] {
	case "before-restart":
		beforeRestart()
	case "after-restart":
		afterRestart()
	case "transactions":
		exerciseTransactions()
	case "saturation":
		verifySaturatedTakeover()
	case "ownership":
		exerciseOwnership()
	default:
		log.Fatal("unknown probe phase")
	}
}
