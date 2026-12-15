-- KEYS[1]=user connections hash key
-- ARGV[1]=connectionId ARGV[2]=expected version prefix (version|)
local raw = redis.call('HGET', KEYS[1], ARGV[1])
if not raw then
  return 0
end
if string.sub(raw, 1, string.len(ARGV[2])) == ARGV[2] then
  return redis.call('HDEL', KEYS[1], ARGV[1])
end
return 0
