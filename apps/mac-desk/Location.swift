import CoreLocation
import Foundation

@MainActor final class OneShotLocation: NSObject, CLLocationManagerDelegate {
  private let manager = CLLocationManager()
  private let window: ReviewWindow
  private var completion: CheckedContinuation<LocationFix, Error>?
  private var timeout: Task<Void, Never>?
  private var requestedAt: Date?

  init(window: ReviewWindow) { self.window = window }

  func fix() async throws -> LocationFix {
    try window.requireCurrent()
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { completion in
        self.completion = completion
        armTimeout(window.remaining, "Location review expired. Start again from Chausar.")
        manager.desiredAccuracy = kCLLocationAccuracyHundredMeters
        manager.delegate = self
        if manager.authorizationStatus == .notDetermined {
          manager.requestWhenInUseAuthorization()
        } else {
          respondToAuthorization()
        }
      }
    } onCancel: {
      Task { @MainActor in
        self.finish(.failure(Problem("Location request cancelled.")))
      }
    }
  }

  // Core Location calls its delegate on the run loop where the manager was initialized.
  nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
    MainActor.assumeIsolated { respondToAuthorization() }
  }

  nonisolated func locationManager(
    _ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]
  ) {
    MainActor.assumeIsolated { receive(locations) }
  }

  private func receive(_ locations: [CLLocation]) {
    guard completion != nil, let requestedAt else { return }
    guard authorized else { return finish(.failure(denied)) }
    let now = Date()
    for location in locations.sorted(by: { $0.timestamp > $1.timestamp }) {
      let fix = LocationFix(
        latitude: location.coordinate.latitude, longitude: location.coordinate.longitude,
        accuracy: location.horizontalAccuracy, capturedAt: location.timestamp)
      if fix.fresh(since: requestedAt, at: now) {
        finish(.success(fix))
        return
      }
    }
    finish(.failure(Problem("Location Services did not provide a fresh fix.")))
  }

  nonisolated func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
    MainActor.assumeIsolated {
      finish(.failure(authorized ? Problem("Location Services could not get a fresh fix.") : denied))
    }
  }

  private var authorized: Bool {
    manager.authorizationStatus == .authorizedAlways
  }

  private var denied: Problem {
    Problem("Location is unavailable. Check Location Services in Mac Privacy & Security.")
  }

  private func respondToAuthorization() {
    guard completion != nil else { return }
    switch manager.authorizationStatus {
    case .notDetermined: break
    case .authorizedAlways:
      guard requestedAt == nil else { return }
      do { try window.requireCurrent() } catch { return finish(.failure(error)) }
      armTimeout(min(20, window.remaining), "Location Services did not provide a fix in time.")
      requestedAt = Date()
      manager.requestLocation()
    case .denied, .restricted: finish(.failure(denied))
    @unknown default: finish(.failure(denied))
    }
  }

  private func armTimeout(_ seconds: TimeInterval, _ message: String) {
    timeout?.cancel()
    timeout = Task {
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      finish(.failure(Problem(message)))
    }
  }

  private func finish(_ result: Result<LocationFix, Error>) {
    guard let completion else { return }
    self.completion = nil
    timeout?.cancel()
    timeout = nil
    manager.delegate = nil
    if requestedAt != nil { manager.stopUpdatingLocation() }
    completion.resume(with: result)
  }
}
