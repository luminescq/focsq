package com.csqtt.client

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The VK access token is a VK account credential shared by every profile slot: after a
 * single VK login, adding a new server must not ask for VK binding again. These tests pin
 * the hash-mode default for profiles that never had an explicit mode selection — the
 * decision behind "a new server inherits the device-wide VK token".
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
    fun newProfileWithoutHashesInheritsGlobalTokenAsAutoApi() {
        // Adding a new server profile after a one-time VK login: no stored mode, no own
        // hashes, device-wide token present -> auto mode, no re-authorization prompt.
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_API,
            defaultVkHashModeForProfile(
                storedMode = null,
                storedHashes = null,
                hasStoredVkToken = true,
            ),
        )
        assertEquals(
            CsqttConstants.VkAutoHash.MODE_AUTO_API,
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
}
