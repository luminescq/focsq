package com.csqtt.client

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The VK access token is a VK account credential shared by every profile slot: after a
 * single VK login, adding a new server must not ask for VK binding again. These tests pin
 * the hash-mode and auth-mode defaults for profiles that never had an explicit mode
 * selection — the decision behind "a new server inherits the device-wide VK token" and
 * the «Авто ВК» pairing that survives VK's anonymous-join ban (error 960).
 */
class VkTokenGlobalizationTest {

    // --- defaultVkHashModeForProfile: a stored mode is always respected ---

    @Test
    fun storedAutoApiModeIsKept() {
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_API,
            defaultVkHashModeForProfile(
                storedMode = CsqttConstants.VkAutoHash.MODE_AUTO_API,
                storedHashes = "hash1,hash2",
                hasStoredVkToken = true,
            ),
        )
    }

    @Test
    fun legacyAutoModeStringNormalizesToAutoApi() {
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_API,
            defaultVkHashModeForProfile(
                storedMode = "auto",
                storedHashes = null,
                hasStoredVkToken = false,
            ),
        )
    }

    @Test
    fun storedAutoJsModeIsKept() {
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            defaultVkHashModeForProfile(
                storedMode = CsqttConstants.VkAutoHash.MODE_AUTO_JS,
                storedHashes = null,
                hasStoredVkToken = true,
            ),
        )
    }

    @Test
    fun storedManualModeIsKeptEvenWithGlobalToken() {
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_MANUAL,
            defaultVkHashModeForProfile(
                storedMode = CsqttConstants.VkAutoHash.MODE_MANUAL,
                storedHashes = "",
                hasStoredVkToken = true,
            ),
        )
    }

    @Test
    fun unknownStoredModeFallsBackToManual() {
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_MANUAL,
            defaultVkHashModeForProfile(
                storedMode = "weird-mode",
                storedHashes = null,
                hasStoredVkToken = true,
            ),
        )
    }

    // --- defaultVkHashModeForProfile: the no-stored-mode default (the actual bug scenario) ---

    @Test
    fun newProfileWithoutHashesInheritsGlobalTokenAsAutoJs() {
        // Adding a new server profile after a one-time VK login: no stored mode, no own
        // hashes, device-wide token present -> «Авто ВК» (auto_js), no re-authorization
        // prompt. auto_js (not auto_api) because VK refuses anonymous joins of API-created
        // calls (error 960), which breaks the auto_api pairing end-to-end.
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            defaultVkHashModeForProfile(
                storedMode = null,
                storedHashes = null,
                hasStoredVkToken = true,
            ),
        )
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            defaultVkHashModeForProfile(
                storedMode = null,
                storedHashes = "   ",
                hasStoredVkToken = true,
            ),
        )
    }

    @Test
    fun newProfileWithoutHashesOrTokenStaysManual() {
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_MANUAL,
            defaultVkHashModeForProfile(
                storedMode = null,
                storedHashes = null,
                hasStoredVkToken = false,
            ),
        )
    }

    @Test
    fun profileWithOwnHashesStaysManualWithoutExplicitMode() {
        // Hashes the user entered themselves keep working in manual mode even though a
        // global token exists — explicit data beats the inherited default.
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_MANUAL,
            defaultVkHashModeForProfile(
                storedMode = null,
                storedHashes = "abcdefghij1234567890",
                hasStoredVkToken = true,
            ),
        )
    }

    // --- defaultVkAuthModeForProfile: the auth mode follows the effective hash-mode default ---

    @Test
    fun newProfileWithInheritedAutoJsHashesGetsAutoJsAuth() {
        // The UI stores «Авто ВК» as auth=auto_js + hash=auto_js; a profile inheriting the
        // auto_js hash default must land on the same pairing so the whole chain stays
        // authenticated (no anonymous VK join, no error 960).
        assertEquals(
            CsqttConstants.VkAuth.MODE_AUTO_JS,
            defaultVkAuthModeForProfile(
                storedAuthMode = null,
                hashMode = CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            ),
        )
    }

    @Test
    fun newProfileWithOtherHashDefaultsKeepsClassicCallsAuth() {
        assertEquals(
            CsqttConstants.VkAuth.MODE_CALLS,
            defaultVkAuthModeForProfile(
                storedAuthMode = null,
                hashMode = CsqttConstants.VkAutoHash.MODE_AUTO_API,
            ),
        )
        assertEquals(
            CsqttConstants.VkAuth.MODE_CALLS,
            defaultVkAuthModeForProfile(
                storedAuthMode = null,
                hashMode = CsqttConstants.VkAutoHash.MODE_MANUAL,
            ),
        )
    }

    @Test
    fun storedAuthModesAreAlwaysRespected() {
        for (hashMode in listOf(
            CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            CsqttConstants.VkAutoHash.MODE_AUTO_API,
            CsqttConstants.VkAutoHash.MODE_MANUAL,
        )) {
            assertEquals(
                CsqttConstants.VkAuth.MODE_CAPTCHA,
                defaultVkAuthModeForProfile(
                    storedAuthMode = CsqttConstants.VkAuth.MODE_CAPTCHA,
                    hashMode = hashMode,
                ),
            )
            assertEquals(
                CsqttConstants.VkAuth.MODE_AUTO_JS,
                defaultVkAuthModeForProfile(
                    storedAuthMode = CsqttConstants.VkAuth.MODE_AUTO_JS,
                    hashMode = hashMode,
                ),
            )
            assertEquals(
                CsqttConstants.VkAuth.MODE_CALLS,
                defaultVkAuthModeForProfile(
                    storedAuthMode = CsqttConstants.VkAuth.MODE_CALLS,
                    hashMode = hashMode,
                ),
            )
        }
    }

    @Test
    fun unknownStoredAuthModeFallsBackToCalls() {
        assertEquals(
            CsqttConstants.VkAuth.MODE_CALLS,
            defaultVkAuthModeForProfile(
                storedAuthMode = "weird-mode",
                hashMode = CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            ),
        )
    }
}
