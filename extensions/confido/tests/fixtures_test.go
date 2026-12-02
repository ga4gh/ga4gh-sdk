package verifier

// Fixture preparation for the separately owned SDK host/ABI qualification.
// Signed synthetic evidence stays here; output is private temporary test data.
import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/json"
	"encoding/pem"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/google/go-tpm/legacy/tpm2"
	"github.com/lestrrat-go/jwx/v3/jwk"
	"github.com/veraison/services/vts/earsigner"
)

func TestGA4GHFixtures(t *testing.T) {
	root := os.Getenv("CONFIDO_GA4GH_FIXTURES")
	if root == "" {
		t.Skip("select a private SDK qualification fixture directory")
	}
	ints := func(data []byte) []int {
		result := make([]int, len(data))
		for i, b := range data {
			result[i] = int(b)
		}
		return result
	}
	for _, name := range []string{"enrolled", "measured", "strict", "measured-negative", "strict-negative"} {
		t.Run(name, func(t *testing.T) {
			cfg, ev, nonce := makeSnapshot(t, name != "enrolled", nil)
			if name == "strict" || name == "strict-negative" {
				cfg, ev, nonce = signFixture(t, true, nil, tpm2.AlgSHA256, &strictFixture{})
			}
			if name == "measured-negative" || name == "strict-negative" {
				var c Configuration
				if json.Unmarshal(cfg, &c) != nil {
					t.Fatal("configuration")
				}
				floor := uint32(0xffffffff)
				c.Model.MinimumGuestSVN = &floor
				cfg = encode(c)
			}
			public, private, err := ed25519.GenerateKey(rand.Reader)
			if err != nil {
				t.Fatal("fixture signing key")
			}
			key, err := jwk.Import(private)
			if err != nil {
				t.Fatal("fixture signing JWK")
			}
			keyJSON := encode(key)
			signer := &earsigner.JWT{}
			if signer.Init(earsigner.Cfg{Alg: "EdDSA"}, keyJSON) != nil {
				t.Fatal("fixture signer")
			}
			engine, err := New(signer, cfg)
			if err != nil {
				t.Fatal("fixture engine")
			}
			defer engine.Close()
			request := append(encode(Request{4, engine.context, nonce, encode(ev), engine.materialSHA256, engine.modelSHA256}), '\n')
			token, err := engine.Verify(t.Context(), request)
			if err != nil {
				t.Fatal("fixture appraisal")
			}
			configuration := map[string]any{
				"schema_version": 2,
				"appraisal": map[string]any{
					"native":            map[string]json.RawMessage{"key": keyJSON, "admission": cfg},
					"selection":         map[string]any{"context": engine.context, "material_sha256": engine.materialSHA256, "model_sha256": engine.modelSHA256, "verifier_key": ints(public)},
					"attempt":           map[string]any{"nonce": ints(nonce), "not_before": time.Now().Unix() - 60, "not_after": time.Now().Unix() + 900},
					"certificate_table": ints(ev.Certificates),
					"budget_ms":         30000,
				},
			}
			pcrs := make([][]int, len(ev.PCRs))
			for i, pcr := range ev.PCRs {
				pcrs[i] = ints(pcr)
			}
			wire := encode(map[string]any{
				"profile": "azure-snp-vtpm-ima/1", "wireVersion": 1,
				"certificate": ints(pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: ev.Certificate})),
				"evidence": map[string]any{"report": ints(ev.HCL), "quote": map[string]any{
					"message": ints(ev.Message), "signature": ints(ev.Signature),
					"pcr_banks": []any{map[string]any{"algo": "Sha256", "pcr_values": pcrs}},
				}, "ima_measurements": ev.IMA},
			})
			dir := filepath.Join(root, name)
			if os.MkdirAll(dir, 0700) != nil {
				t.Fatal("fixture directory")
			}
			for filename, data := range map[string][]byte{
				"configuration.json": encode(configuration), "request.json": request, "token.jwt": token, "wire.json": wire,
			} {
				if os.WriteFile(filepath.Join(dir, filename), data, 0600) != nil {
					t.Fatal("fixture file")
				}
			}
		})
	}
}
