# Notifications test fixtures

- `fcm-test-service-account.json` contains a throwaway service-account shape
  with a generated 2048-bit RSA key. It is used only to test local provider
  configuration validation and RS256 assertion construction. It is not a real
  Google credential, must never be sent to a provider, and grants no access.
