# Install this directory at device/kairo/cuttlefish in the platform checkout.
$(call inherit-product, device/google/cuttlefish/vsoc_x86_64_only/phone/aosp_cf.mk)

PRODUCT_NAME := kairo_cf_phone
PRODUCT_DEVICE := vsoc_x86_64_only
PRODUCT_BRAND := Kairo
PRODUCT_MODEL := Kairo OS Virtual Phone
PRODUCT_PACKAGE_OVERLAYS += device/kairo/cuttlefish/overlay
